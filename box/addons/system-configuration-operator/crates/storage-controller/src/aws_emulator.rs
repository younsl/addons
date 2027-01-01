use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_sdk_ec2::types::{
    BlockDeviceMapping, EbsBlockDevice, IamInstanceProfileSpecification, InstanceStateName,
    InstanceType, ResourceType, Tag, TagSpecification, VolumeAttachmentState, VolumeType,
};
use aws_sdk_ssm::types::{InstanceInformationStringFilter, PingStatus};

use crate::autoscaler::instance_volume::crd::{InstanceStatus, InstanceVolumeAutoscaler};
use crate::autoscaler::instance_volume::policy::tests::{
    by_id, by_tags, iva, with_scale_up, with_utilization,
};
use crate::autoscaler::instance_volume::resizer::tests::{FakeAutoscalers, FakeSsm, Rec, config};
use crate::autoscaler::instance_volume::resizer::{
    APPLY_RESULT_APPLIED, APPLY_RESULT_FALLBACK, Options, Resizer, SsmApi, status,
};
use crate::autoscaler::{ScalingPolicyType, SelectPolicy};
use crate::awsx::{ApiError, Clients, CommandResult, ModifySpec};
use crate::config::Config;
use crate::recstore::{ACTION_INCREASE, Entry, Store};
use crate::scripts;
use crate::throughput::tests_support::recommender_on;

const AMI: &str =
    "resolve:ssm:/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64";
const ROOT_DEVICE: &str = "/dev/xvda";
const ROOT_GIB: i32 = 20;
const SSM_ROLE_POLICY: &str = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore";
const EC2_TRUST_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"ec2.amazonaws.com"},"Action":"sts:AssumeRole"}]}"#;

fn region() -> String {
    std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into())
}

/// These tests must never launch instances in a real account.
fn require_emulator() {
    let endpoint = std::env::var("AWS_ENDPOINT_URL").unwrap_or_default();
    assert!(
        endpoint.starts_with("https://127.0.0.1:") || endpoint.starts_with("https://localhost:"),
        "AWS_ENDPOINT_URL={endpoint:?} is not a local AWS Emulator, run `make emulator-test`"
    );
}

fn unique(prefix: &str) -> String {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    format!("{prefix}-{nanos}-{}", SEQ.fetch_add(1, Ordering::Relaxed))
}

async fn sdk_config() -> aws_config::SdkConfig {
    require_emulator();
    aws_config::defaults(aws_config::BehaviorVersion::latest())
        .region(aws_config::Region::new(region()))
        .load()
        .await
}

async fn clients() -> Clients {
    require_emulator();
    let mut clients = Clients::new(&region()).await;
    clients.poll_interval = Duration::from_millis(100);
    clients
}

async fn launch(
    ec2: &aws_sdk_ec2::Client,
    tags: &[(&str, &str)],
    instance_profile: Option<&str>,
) -> String {
    let mut tag_spec = TagSpecification::builder().resource_type(ResourceType::Instance);
    for (k, v) in tags {
        tag_spec = tag_spec.tags(Tag::builder().key(*k).value(*v).build());
    }
    let out = ec2
        .run_instances()
        .image_id(AMI)
        .instance_type(InstanceType::M6iLarge)
        .min_count(1)
        .max_count(1)
        .block_device_mappings(
            BlockDeviceMapping::builder()
                .device_name(ROOT_DEVICE)
                .ebs(
                    EbsBlockDevice::builder()
                        .volume_size(ROOT_GIB)
                        .volume_type(VolumeType::Gp3)
                        .build(),
                )
                .build(),
        )
        .tag_specifications(tag_spec.build())
        .set_iam_instance_profile(instance_profile.map(|name| {
            IamInstanceProfileSpecification::builder()
                .name(name)
                .build()
        }))
        .send()
        .await
        .expect("run instances");
    let id = out.instances()[0]
        .instance_id()
        .expect("instance id")
        .to_string();
    wait_running(ec2, &id).await;
    id
}

async fn wait_running(ec2: &aws_sdk_ec2::Client, instance_id: &str) {
    for _ in 0..60 {
        let out = ec2
            .describe_instances()
            .instance_ids(instance_id)
            .send()
            .await
            .expect("describe instances");
        let state = out
            .reservations()
            .iter()
            .flat_map(aws_sdk_ec2::types::Reservation::instances)
            .find_map(|i| i.state().and_then(|s| s.name()).cloned());
        if state == Some(InstanceStateName::Running) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("{instance_id} never reached running");
}

async fn ssm_instance_profile(iam: &aws_sdk_iam::Client) -> String {
    let name = unique("volume-autoscaler-ssm");
    iam.create_role()
        .role_name(&name)
        .assume_role_policy_document(EC2_TRUST_POLICY)
        .send()
        .await
        .expect("create role");
    iam.attach_role_policy()
        .role_name(&name)
        .policy_arn(SSM_ROLE_POLICY)
        .send()
        .await
        .expect("attach policy");
    iam.create_instance_profile()
        .instance_profile_name(&name)
        .send()
        .await
        .expect("create instance profile");
    iam.add_role_to_instance_profile()
        .instance_profile_name(&name)
        .role_name(&name)
        .send()
        .await
        .expect("add role to instance profile");
    name
}

async fn wait_ssm_online(ssm: &aws_sdk_ssm::Client, instance_id: &str) {
    for _ in 0..60 {
        let out = ssm
            .describe_instance_information()
            .filters(
                InstanceInformationStringFilter::builder()
                    .key("InstanceIds")
                    .values(instance_id)
                    .build()
                    .expect("filter"),
            )
            .send()
            .await
            .expect("describe instance information");
        if out
            .instance_information_list()
            .iter()
            .any(|i| i.ping_status() == Some(&PingStatus::Online))
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("{instance_id} never came online in SSM");
}

async fn root_volume(clients: &Clients, instance_id: &str) -> (String, i32) {
    let inst = clients
        .describe_target_instances()
        .await
        .expect("describe target instances")
        .into_iter()
        .find(|i| i.id == instance_id)
        .expect("launched instance discovered");
    let sizes = clients
        .volume_sizes(std::slice::from_ref(&inst.root_volume_id))
        .await
        .expect("volume sizes");
    let size = sizes[&inst.root_volume_id];
    (inst.root_volume_id, size)
}

async fn wait_completed(clients: &Clients, volume: &str) {
    for _ in 0..60 {
        let last = clients.describe_last_modification(volume).await.unwrap();
        if last.is_some_and(|m| m.state == "completed") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("the modification of {volume} never completed");
}

async fn managed_instance(cfg: &aws_config::SdkConfig, suite: &str) -> String {
    let profile = ssm_instance_profile(&aws_sdk_iam::Client::new(cfg)).await;
    let ec2 = aws_sdk_ec2::Client::new(cfg);
    let id = launch(&ec2, &[("Suite", suite)], Some(&profile)).await;
    wait_ssm_online(&aws_sdk_ssm::Client::new(cfg), &id).await;
    id
}

/// Answers per instance, so the order of concurrent measurements does not matter.
struct Guests(HashMap<String, Result<&'static str, &'static str>>);

#[async_trait::async_trait]
impl SsmApi for Guests {
    async fn run_script(
        &self,
        instance_id: &str,
        _: &str,
        _: Duration,
    ) -> Result<CommandResult, ApiError> {
        self.0[instance_id]
            .map(|stdout| CommandResult {
                stdout: stdout.into(),
                ..CommandResult::default()
            })
            .map_err(ApiError::new)
    }
}

struct Scene {
    resizer: Arc<Resizer>,
    rec: Arc<Rec>,
    autoscalers: Arc<FakeAutoscalers>,
}

impl Scene {
    fn new(
        cfg: Config,
        ec2: Arc<Clients>,
        ssm: Arc<dyn SsmApi>,
        ivas: Vec<InstanceVolumeAutoscaler>,
        recs: Option<Arc<Store>>,
    ) -> Self {
        let rec = Arc::new(Rec::default());
        let autoscalers = Arc::new(FakeAutoscalers {
            ivas,
            ..FakeAutoscalers::default()
        });
        let options = Options {
            autoscalers: Some(autoscalers.clone()),
            recs,
            ..Options::default()
        };
        Self {
            resizer: Arc::new(Resizer::new(Arc::new(cfg), ec2, ssm, rec.clone(), options)),
            rec,
            autoscalers,
        }
    }

    async fn pass(&self) -> BTreeMap<String, InstanceStatus> {
        self.resizer.reconcile().await.unwrap();
        self.autoscalers
            .patched
            .lock()
            .unwrap()
            .drain(..)
            .flat_map(|(_, status)| status.instances)
            .map(|entry| (entry.instance_id.clone(), entry))
            .collect()
    }
}

fn usage(percent: &str) -> Arc<FakeSsm> {
    Arc::new(FakeSsm {
        measurements: Mutex::new(vec![Ok(percent.into())]),
        ..FakeSsm::default()
    })
}

fn limited(cfg: &aws_config::SdkConfig, key: &str, secret: &str) -> Clients {
    let credentials = aws_sdk_ec2::config::Credentials::new(key, secret, None, None, "test");
    let cfg = cfg
        .clone()
        .into_builder()
        .credentials_provider(aws_sdk_ec2::config::SharedCredentialsProvider::new(
            credentials,
        ))
        .build();
    let mut clients = Clients::from_parts(
        Box::new(aws_sdk_ec2::Client::new(&cfg)),
        Box::new(aws_sdk_ssm::Client::new(&cfg)),
    );
    clients.poll_interval = Duration::from_millis(100);
    clients
}

async fn clients_allowed(cfg: &aws_config::SdkConfig, actions: &[&str]) -> Clients {
    let iam = aws_sdk_iam::Client::new(cfg);
    let user = unique("limited");
    iam.create_user().user_name(&user).send().await.unwrap();
    let policy = serde_json::json!({
        "Version": "2012-10-17",
        "Statement": [{"Effect": "Allow", "Action": actions, "Resource": "*"}],
    });
    iam.put_user_policy()
        .user_name(&user)
        .policy_name("limited")
        .policy_document(policy.to_string())
        .send()
        .await
        .unwrap();
    let created = iam.create_access_key().user_name(&user).send().await;
    let created = created.unwrap();
    let key = created.access_key().unwrap();
    limited(cfg, key.access_key_id(), key.secret_access_key())
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn root_volume_grows_through_modification_states() {
    let cfg = sdk_config().await;
    let suite = unique("grow");
    let id = launch(
        &aws_sdk_ec2::Client::new(&cfg),
        &[("Name", "emulator-node"), ("Suite", &suite)],
        None,
    )
    .await;
    let clients = clients().await;

    let inst = clients
        .describe_target_instances()
        .await
        .unwrap()
        .into_iter()
        .find(|i| i.id == id)
        .unwrap();
    assert_eq!(inst.name, "emulator-node");
    assert_eq!(inst.tags["Suite"], suite);
    assert_eq!(inst.root_device_name, ROOT_DEVICE);
    assert!(inst.root_volume_id.starts_with("vol-"));
    let volume = inst.root_volume_id;
    assert_eq!(root_volume(&clients, &id).await, (volume.clone(), ROOT_GIB));

    assert_eq!(
        clients.describe_last_modification(&volume).await.unwrap(),
        None,
        "InvalidVolumeModification.NotFound reads as never modified"
    );

    clients
        .modify_volume(
            &volume,
            ModifySpec {
                size_gib: 25,
                ..ModifySpec::default()
            },
        )
        .await
        .unwrap();
    let m = clients
        .describe_last_modification(&volume)
        .await
        .unwrap()
        .expect("modification recorded");
    assert_eq!(m.state, "modifying");
    assert_eq!(m.target_gib, 25);
    assert!(m.start_time.is_some());

    let err = clients
        .modify_volume(
            &volume,
            ModifySpec {
                size_gib: 30,
                ..ModifySpec::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code.as_deref(), Some("IncorrectModificationState"));
    assert!(
        err.message
            .contains(&format!("modify volume {volume} to 30 GiB"))
    );

    clients
        .wait_for_modification(&volume, Duration::from_secs(10))
        .await
        .unwrap();
    let state = clients
        .describe_last_modification(&volume)
        .await
        .unwrap()
        .unwrap()
        .state;
    assert!(
        matches!(state.as_str(), "optimizing" | "completed"),
        "{state}"
    );

    assert_eq!(root_volume(&clients, &id).await, (volume, 25));
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn throughput_and_iops_ride_along_with_the_resize() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = clients().await;
    let (volume, _) = root_volume(&clients, &id).await;

    clients
        .modify_volume(
            &volume,
            ModifySpec {
                size_gib: 30,
                throughput_mibps: 250,
                iops: 4000,
            },
        )
        .await
        .unwrap();
    clients
        .wait_for_modification(&volume, Duration::from_secs(10))
        .await
        .unwrap();

    let attached = clients
        .describe_attached_volumes(std::slice::from_ref(&id))
        .await
        .unwrap();
    let vols = &attached[&id];
    assert_eq!(vols.len(), 1);
    assert_eq!(vols[0].id, volume);
    assert_eq!(vols[0].device, ROOT_DEVICE);
    assert_eq!(vols[0].kind, "gp3");
    assert_eq!(vols[0].size_gib, 30);
    assert_eq!(vols[0].throughput_mibps, 250);
    assert_eq!(vols[0].iops, 4000);

    let caps = clients
        .describe_instance_type_ebs_caps(&["m6i.large".to_string()])
        .await
        .unwrap();
    let caps = caps["m6i.large"];
    assert!(caps.baseline_mbps > 0.0);
    assert!(caps.maximum_mbps >= caps.baseline_mbps);
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn run_script_reports_guest_output_and_failures() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let profile = ssm_instance_profile(&aws_sdk_iam::Client::new(&cfg)).await;
    let managed = launch(&ec2, &[], Some(&profile)).await;
    let unmanaged = launch(&ec2, &[], None).await;
    wait_ssm_online(&aws_sdk_ssm::Client::new(&cfg), &managed).await;
    let clients = clients().await;
    let timeout = Duration::from_secs(30);

    let ok = clients
        .run_script(&managed, "echo 87", timeout)
        .await
        .unwrap();
    assert_eq!(ok.status, "Success");
    assert_eq!(ok.exit_code, 0);
    assert_eq!(ok.stdout, "87\n");

    let err = clients
        .run_script(&managed, "no-such-command", timeout)
        .await
        .unwrap_err();
    assert!(
        err.message.contains("ended with status Failed (exit 127)"),
        "{}",
        err.message
    );

    let err = clients
        .run_script(&unmanaged, "echo 1", timeout)
        .await
        .unwrap_err();
    assert!(
        err.message
            .starts_with(&format!("send command to {unmanaged}:")),
        "{}",
        err.message
    );
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn reconcile_grows_a_tagged_instance_end_to_end() {
    let cfg = sdk_config().await;
    let suite = unique("reconcile");
    let id = launch(
        &aws_sdk_ec2::Client::new(&cfg),
        &[("Name", "emulator-node"), ("Suite", &suite)],
        None,
    )
    .await;
    let clients = Arc::new(clients().await);
    let ssm = Arc::new(FakeSsm {
        measurements: Mutex::new(vec![Ok("90\n".into()), Ok("45\n".into())]),
        ..FakeSsm::default()
    });
    let rec = Arc::new(Rec::default());
    let autoscalers = Arc::new(FakeAutoscalers {
        ivas: vec![iva("emulator", by_tags(&[("Suite", &suite)]))],
        ..FakeAutoscalers::default()
    });
    let resizer = Arc::new(Resizer::new(
        Arc::new(config()),
        clients.clone(),
        ssm.clone(),
        rec.clone(),
        Options {
            autoscalers: Some(autoscalers.clone()),
            ..Options::default()
        },
    ));

    assert!(resizer.reconcile().await.unwrap() >= 1);

    assert_eq!(
        rec.resizes.lock().unwrap().clone(),
        vec![(true, "emulator".to_string())]
    );
    assert_eq!(
        ssm.scripts.lock().unwrap().clone(),
        vec![
            scripts::MEASURE_ROOT_FS.to_string(),
            scripts::RESIZE_ROOT_FS.to_string(),
            scripts::MEASURE_ROOT_FS.to_string(),
        ]
    );
    let (volume, size) = root_volume(&clients, &id).await;
    assert!(size > ROOT_GIB, "grew past {ROOT_GIB} GiB: {size}");
    assert_eq!(
        rec.sizes.lock().unwrap().clone(),
        vec![(id.clone(), ROOT_GIB), (id.clone(), size)]
    );
    let m = clients
        .describe_last_modification(&volume)
        .await
        .unwrap()
        .expect("modification recorded");
    assert_eq!(m.target_gib, size);
    let patched = autoscalers.patched.lock().unwrap().clone();
    assert_eq!(
        patched.last().map(|(name, _)| name.as_str()),
        Some("emulator")
    );
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn only_running_instances_are_discovered() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let running = launch(&ec2, &[], None).await;
    let stopped = launch(&ec2, &[], None).await;
    let terminated = launch(&ec2, &[], None).await;
    let stop = ec2.stop_instances().instance_ids(&stopped);
    stop.send().await.unwrap();
    let terminate = ec2.terminate_instances().instance_ids(&terminated);
    terminate.send().await.unwrap();

    let found = clients().await.describe_target_instances().await.unwrap();
    let ids: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
    assert!(ids.contains(&running.as_str()));
    assert!(!ids.contains(&stopped.as_str()));
    assert!(!ids.contains(&terminated.as_str()));
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_deleted_volume_does_not_hide_the_others() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let id = launch(&ec2, &[], None).await;
    let clients = clients().await;
    let (volume, _) = root_volume(&clients, &id).await;
    let gone = "vol-0123456789abcdef0".to_string();

    let by_id = ec2.describe_volumes().volume_ids(&volume).volume_ids(&gone);
    let err = ApiError::from_sdk(&by_id.send().await.unwrap_err());
    assert_eq!(err.code.as_deref(), Some("InvalidVolume.NotFound"));

    let sizes = clients.volume_sizes(&[volume.clone(), gone]).await.unwrap();
    assert_eq!(sizes, HashMap::from([(volume, ROOT_GIB)]));
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn rejected_modifications_keep_the_code_and_the_volume() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = clients().await;
    let (volume, _) = root_volume(&clients, &id).await;
    let missing = "vol-0123456789abcdef0";
    let spec = |size_gib, throughput_mibps, iops| ModifySpec {
        size_gib,
        throughput_mibps,
        iops,
    };
    for (volume, spec, code) in [
        (volume.as_str(), spec(10, 0, 0), "InvalidParameterValue"),
        (volume.as_str(), spec(30, 9999, 0), "InvalidParameterValue"),
        (
            volume.as_str(),
            spec(30, 2000, 3000),
            "InvalidParameterValue",
        ),
        (missing, spec(30, 0, 0), "InvalidVolume.NotFound"),
    ] {
        let err = clients.modify_volume(volume, spec).await.unwrap_err();
        assert_eq!(err.code.as_deref(), Some(code), "{err}");
    }
    assert_eq!(root_volume(&clients, &id).await, (volume.clone(), ROOT_GIB));
    let err = clients
        .wait_for_modification(&volume, Duration::from_millis(300))
        .await
        .unwrap_err();
    assert!(err.message.contains("did not reach optimizing"), "{err}");
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn attached_volumes_and_instance_types_are_described() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let id = launch(&ec2, &[], None).await;
    let found = ec2.describe_instances().instance_ids(&id).send().await;
    let found = found.unwrap();
    let zone = found.reservations()[0].instances()[0]
        .placement()
        .and_then(|p| p.availability_zone())
        .unwrap();
    let data = ec2
        .create_volume()
        .availability_zone(zone)
        .size(8)
        .volume_type(VolumeType::Gp3)
        .send()
        .await
        .unwrap();
    let data = data.volume_id().unwrap();
    let attach = ec2.attach_volume().volume_id(data).instance_id(&id);
    let mut attached = attach.clone().device("/dev/sdf").send().await;
    for _ in 0..25 {
        if attached.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        attached = attach.clone().device("/dev/sdf").send().await;
    }
    attached.expect("attach the data volume");
    for _ in 0..50 {
        let state = ec2
            .describe_volumes()
            .volume_ids(data)
            .send()
            .await
            .unwrap();
        let attachments = state.volumes()[0].attachments();
        if attachments
            .iter()
            .any(|a| a.state() == Some(&VolumeAttachmentState::Attached))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let clients = clients().await;
    let volumes = clients
        .describe_attached_volumes(std::slice::from_ref(&id))
        .await
        .unwrap();
    let mut devices: Vec<&str> = volumes[&id].iter().map(|v| v.device.as_str()).collect();
    devices.sort_unstable();
    assert_eq!(devices, ["/dev/sdf", ROOT_DEVICE]);

    let types = ["m6i.large".to_string(), "c6i.large".to_string()];
    let caps = clients.describe_instance_type_ebs_caps(&types).await;
    assert_eq!(caps.unwrap().len(), 2);
    let err = clients
        .describe_instance_type_ebs_caps(&["zz9.large".to_string()])
        .await
        .unwrap_err();
    assert_eq!(err.code.as_deref(), Some("InvalidInstanceType"));
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn every_gate_leaves_the_volume_alone() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = Arc::new(clients().await);
    let (volume, _) = root_volume(&clients, &id).await;
    let policy = || iva("gate", by_id(&id));
    let mut capped = policy();
    capped.spec.max_capacity =
        k8s_openapi::apimachinery::pkg::api::resource::Quantity("21Gi".into());
    let dry_run = Config {
        dry_run: true,
        ..config()
    };
    let paused = with_scale_up(policy(), Some(SelectPolicy::Disabled), &[]);
    for (case, cfg, ivas, percent, reason) in [
        (
            "below",
            config(),
            vec![policy()],
            "79",
            status::REASON_BELOW_TARGET,
        ),
        (
            "dry run",
            dry_run,
            vec![policy()],
            "90",
            status::REASON_DRY_RUN,
        ),
        (
            "capped",
            config(),
            vec![capped],
            "90",
            status::REASON_MAX_CAPACITY,
        ),
        (
            "paused",
            config(),
            vec![paused],
            "90",
            status::REASON_SCALING_DISABLED,
        ),
        (
            "ambiguous",
            config(),
            vec![policy(), iva("other", by_id(&id))],
            "90",
            status::REASON_AMBIGUOUS,
        ),
        (
            "garbled",
            config(),
            vec![policy()],
            "n/a",
            status::REASON_FAILED_METRIC,
        ),
    ] {
        let scene = Scene::new(cfg, clients.clone(), usage(percent), ivas, None);
        let entries = scene.pass().await;
        assert_eq!(entries[&id].reason, reason, "{case}");
        assert_eq!(
            clients.describe_last_modification(&volume).await.unwrap(),
            None,
            "{case}"
        );
    }
    assert_eq!(root_volume(&clients, &id).await, (volume, ROOT_GIB));
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_grown_volume_waits_for_the_cooldown() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = Arc::new(clients().await);
    let policy = with_scale_up(
        iva("grow", by_id(&id)),
        None,
        &[(ScalingPolicyType::GiB, 7)],
    );
    let scene = Scene::new(config(), clients.clone(), usage("90"), vec![policy], None);

    let first = scene.pass().await;
    assert_eq!(first[&id].reason, status::REASON_SUCCEEDED_RESCALE);
    let (volume, size) = root_volume(&clients, &id).await;
    assert_eq!(size, ROOT_GIB + 7);

    wait_completed(&clients, &volume).await;
    let second = scene.pass().await;
    assert_eq!(second[&id].reason, status::REASON_COOLDOWN);
    assert!(second[&id].cooldown_until.is_some());
    assert_eq!(root_volume(&clients, &id).await, (volume, size));
    assert_eq!(scene.rec.resizes.lock().unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_recommendation_ec2_rejects_still_grows_the_volume() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let clients = Arc::new(clients().await);
    let mut settings = config();
    settings.throughput_recommendation.apply_on_resize = true;
    settings.throughput_recommendation.interval = Duration::from_hours(1);
    for (iops, result, expected) in [
        (3000, APPLY_RESULT_FALLBACK, (125, 3000)),
        (8000, APPLY_RESULT_APPLIED, (2000, 8000)),
    ] {
        let id = launch(&ec2, &[], None).await;
        let (volume, _) = root_volume(&clients, &id).await;
        let recs = Arc::new(Store::new());
        recs.publish(
            &volume,
            Entry {
                action: ACTION_INCREASE.into(),
                throughput_mibps: 2000,
                iops,
                current_mibps: 125,
                current_iops: 3000,
                observed_at: Some(chrono::Utc::now()),
                ..Entry::default()
            },
        );
        let policy = iva("combined", by_id(&id));
        let scene = Scene::new(
            settings.clone(),
            clients.clone(),
            usage("90"),
            vec![policy],
            Some(recs),
        );
        let entries = scene.pass().await;
        assert_eq!(entries[&id].reason, status::REASON_SUCCEEDED_RESCALE);
        assert_eq!(scene.rec.applies.lock().unwrap().clone(), vec![result]);
        let attached = clients
            .describe_attached_volumes(std::slice::from_ref(&id))
            .await
            .unwrap();
        let volume = &attached[&id][0];
        assert!(volume.size_gib > ROOT_GIB);
        assert_eq!((volume.throughput_mibps, volume.iops), expected);
    }
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_measured_peak_reaches_the_volume_with_the_next_growth() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = Arc::new(clients().await);
    let recs = Arc::new(Store::new());
    let recommender = recommender_on(clients.clone(), (&id, "m6i.large"), 120.0, recs.clone());
    assert_eq!(recommender.reconcile().await.unwrap(), 1);
    let (volume, _) = root_volume(&clients, &id).await;
    let advice = recs.lookup(&volume, Duration::from_hours(1)).unwrap();
    assert_eq!(advice.action, ACTION_INCREASE);
    assert!(advice.throughput_mibps > 125, "{advice:?}");

    let mut settings = config();
    settings.throughput_recommendation.apply_on_resize = true;
    settings.throughput_recommendation.interval = Duration::from_hours(1);
    let policy = iva("chain", by_id(&id));
    let scene = Scene::new(
        settings,
        clients.clone(),
        usage("90"),
        vec![policy],
        Some(recs),
    );
    scene.pass().await;
    let attached = clients
        .describe_attached_volumes(std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(attached[&id][0].throughput_mibps, advice.throughput_mibps);
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn one_broken_instance_does_not_hold_back_the_others() {
    let cfg = sdk_config().await;
    let ec2 = aws_sdk_ec2::Client::new(&cfg);
    let suite = unique("fleet");
    let tags = [("Suite", suite.as_str())];
    let (full, broken, calm) = tokio::join!(
        launch(&ec2, &tags, None),
        launch(&ec2, &tags, None),
        launch(&ec2, &tags, None),
    );
    let guests = Guests(HashMap::from([
        (full.clone(), Ok("91")),
        (broken.clone(), Err("agent offline")),
        (calm.clone(), Ok("12")),
    ]));
    let clients = Arc::new(clients().await);
    let policy = iva("fleet", by_tags(&tags));
    let scene = Scene::new(
        config(),
        clients.clone(),
        Arc::new(guests),
        vec![policy],
        None,
    );
    let entries = scene.pass().await;
    assert_eq!(entries[&full].reason, status::REASON_SUCCEEDED_RESCALE);
    assert_eq!(entries[&broken].reason, status::REASON_FAILED_METRIC);
    assert_eq!(entries[&calm].reason, status::REASON_BELOW_TARGET);
    assert!(root_volume(&clients, &full).await.1 > ROOT_GIB);
    assert_eq!(root_volume(&clients, &broken).await.1, ROOT_GIB);
    assert_eq!(root_volume(&clients, &calm).await.1, ROOT_GIB);
}

/// The emulated guest has `df` but no `growpart`, which is the failure between the two halves of a growth.
#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_real_guest_is_measured_and_a_failed_filesystem_step_is_reported() {
    let cfg = sdk_config().await;
    let suite = unique("guest");
    let id = managed_instance(&cfg, &suite).await;
    let clients = Arc::new(clients().await);
    let settings = Config {
        ssm_command_timeout: Duration::from_secs(30),
        ..config()
    };
    let scene = |percent| {
        Scene::new(
            settings.clone(),
            clients.clone(),
            clients.clone(),
            vec![with_utilization(iva("guest", by_id(&id)), percent)],
            None,
        )
    };
    let calm = scene(95);
    let entries = calm.pass().await;
    assert_eq!(entries[&id].reason, status::REASON_BELOW_TARGET);
    let measured = entries[&id].current_utilization.unwrap();
    assert!((1..95).contains(&measured), "{measured}");

    let full = scene(1);
    let entries = full.pass().await;
    assert_eq!(entries[&id].reason, status::REASON_FAILED_RESCALE);
    assert!(
        entries[&id].message.contains("resize filesystem"),
        "{}",
        entries[&id].message
    );
    let (volume, size) = root_volume(&clients, &id).await;
    assert!(size > ROOT_GIB, "the volume itself has grown");

    wait_completed(&clients, &volume).await;
    let entries = full.pass().await;
    assert_eq!(entries[&id].reason, status::REASON_COOLDOWN);
    assert_eq!(root_volume(&clients, &id).await.1, size);
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn an_unmanaged_instance_or_a_short_timeout_fails_the_measurement_only() {
    let cfg = sdk_config().await;
    let id = launch(&aws_sdk_ec2::Client::new(&cfg), &[], None).await;
    let clients = Arc::new(clients().await);
    for seconds in [5, 30] {
        let settings = Config {
            ssm_command_timeout: Duration::from_secs(seconds),
            ..config()
        };
        let policy = iva("unmanaged", by_id(&id));
        let scene = Scene::new(
            settings,
            clients.clone(),
            clients.clone(),
            vec![policy],
            None,
        );
        let entries = scene.pass().await;
        assert_eq!(entries[&id].reason, status::REASON_FAILED_METRIC);
        assert!(
            entries[&id].message.contains("send command to"),
            "{}",
            entries[&id].message
        );
    }
}

#[tokio::test]
#[ignore = "needs AWS Emulator, run `make emulator-test`"]
async fn a_missing_permission_is_named_and_changes_nothing() {
    let cfg = sdk_config().await;
    let suite = unique("denied");
    let id = managed_instance(&cfg, &suite).await;
    let admin = clients().await;
    let (volume, _) = root_volume(&admin, &id).await;
    let policy = || vec![iva("denied", by_id(&id))];

    let blind = Arc::new(clients_allowed(&cfg, &["ssm:*"]).await);
    let err = blind.describe_target_instances().await.unwrap_err();
    assert_eq!(err.code.as_deref(), Some("UnauthorizedOperation"));
    let scene = Scene::new(config(), blind, usage("90"), policy(), None);
    assert!(scene.resizer.reconcile().await.is_err());
    assert_eq!(scene.rec.errors.lock().unwrap().clone(), vec!["discover"]);

    let reader = clients_allowed(&cfg, &["ec2:Describe*"]).await;
    let err = reader
        .run_script(&id, "echo 1", Duration::from_secs(30))
        .await
        .unwrap_err();
    assert!(err.message.contains("send command to"), "{err}");
    let scene = Scene::new(config(), Arc::new(reader), usage("90"), policy(), None);
    let entries = scene.pass().await;
    assert_eq!(entries[&id].reason, status::REASON_FAILED_RESCALE);
    assert!(
        entries[&id].message.contains("UnauthorizedOperation"),
        "{}",
        entries[&id].message
    );
    assert_eq!(root_volume(&admin, &id).await, (volume, ROOT_GIB));
}
