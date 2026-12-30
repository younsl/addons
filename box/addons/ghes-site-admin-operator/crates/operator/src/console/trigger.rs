//! Manual sync requests, one queue per kind, each read by its controller
//! through `Controller::reconcile_on`.

use futures::Stream;
use kube::Resource;
use kube::runtime::reflector::ObjectRef;
use tokio::sync::mpsc;

use super::Kind;
use crate::crd::{ActionsSync, Organization, PushMirror, Team};

const CAPACITY: usize = 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the sync queue is full, try again shortly")]
    Full,
    #[error("the controllers have stopped")]
    Closed,
}

pub struct Triggers {
    teams: mpsc::Sender<ObjectRef<Team>>,
    organizations: mpsc::Sender<ObjectRef<Organization>>,
    push_mirrors: mpsc::Sender<ObjectRef<PushMirror>>,
    actions_syncs: mpsc::Sender<ObjectRef<ActionsSync>>,
}

pub struct Receivers {
    pub teams: mpsc::Receiver<ObjectRef<Team>>,
    pub organizations: mpsc::Receiver<ObjectRef<Organization>>,
    pub push_mirrors: mpsc::Receiver<ObjectRef<PushMirror>>,
    pub actions_syncs: mpsc::Receiver<ObjectRef<ActionsSync>>,
}

pub fn channels() -> (Triggers, Receivers) {
    let (teams, teams_rx) = mpsc::channel(CAPACITY);
    let (organizations, organizations_rx) = mpsc::channel(CAPACITY);
    let (push_mirrors, push_mirrors_rx) = mpsc::channel(CAPACITY);
    let (actions_syncs, actions_syncs_rx) = mpsc::channel(CAPACITY);
    (
        Triggers {
            teams,
            organizations,
            push_mirrors,
            actions_syncs,
        },
        Receivers {
            teams: teams_rx,
            organizations: organizations_rx,
            push_mirrors: push_mirrors_rx,
            actions_syncs: actions_syncs_rx,
        },
    )
}

fn send<K>(tx: &mpsc::Sender<ObjectRef<K>>, name: &str) -> Result<(), Error>
where
    K: Resource<DynamicType = ()>,
{
    tx.try_send(ObjectRef::new(name)).map_err(|e| match e {
        mpsc::error::TrySendError::Full(_) => Error::Full,
        mpsc::error::TrySendError::Closed(_) => Error::Closed,
    })
}

impl Triggers {
    pub fn send(&self, kind: Kind, name: &str) -> Result<(), Error> {
        match kind {
            Kind::Team => send(&self.teams, name),
            Kind::Organization => send(&self.organizations, name),
            Kind::PushMirror => send(&self.push_mirrors, name),
            Kind::ActionsSync => send(&self.actions_syncs, name),
        }
    }
}

pub fn stream<K>(
    rx: mpsc::Receiver<ObjectRef<K>>,
) -> impl Stream<Item = ObjectRef<K>> + Send + 'static
where
    K: Resource + Send + 'static,
    K::DynamicType: Send,
{
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|r| (r, rx)) })
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;

    use super::*;

    #[tokio::test]
    async fn requests_reach_the_stream_of_their_kind() {
        let (triggers, rx) = channels();
        triggers.send(Kind::Team, "platform").unwrap();
        triggers.send(Kind::ActionsSync, "actions").unwrap();
        let mut teams = Box::pin(stream(rx.teams));
        assert_eq!(teams.next().await.unwrap().name, "platform");
        let mut actions = Box::pin(stream(rx.actions_syncs));
        assert_eq!(actions.next().await.unwrap().name, "actions");
        drop(rx.organizations);
        assert!(matches!(
            triggers.send(Kind::Organization, "acme"),
            Err(Error::Closed)
        ));
    }

    #[test]
    fn a_full_queue_is_reported() {
        let (triggers, _rx) = channels();
        for _ in 0..CAPACITY {
            triggers.send(Kind::PushMirror, "m").unwrap();
        }
        assert!(matches!(
            triggers.send(Kind::PushMirror, "m"),
            Err(Error::Full)
        ));
    }
}
