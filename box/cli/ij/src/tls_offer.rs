//! Checks the key exchange the AWS SDK clients offer.

use std::io::Read as _;
use std::net::TcpListener;
use std::thread::JoinHandle;
use std::time::Duration;

use aws_config::{BehaviorVersion, Region};
use aws_credential_types::Credentials;

const SUPPORTED_GROUPS: u16 = 10;
const KEY_SHARE: u16 = 51;
const X25519_MLKEM768: u16 = 0x11ec;
const X25519: u16 = 0x001d;

#[derive(Debug, Default)]
struct Offer {
    groups: Vec<u16>,
    key_shares: Vec<u16>,
}

fn listen() -> (String, JoinHandle<Offer>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let reading = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut header = [0; 5];
        stream.read_exact(&mut header).unwrap();
        let mut record = vec![0; usize::from(u16::from_be_bytes([header[3], header[4]]))];
        stream.read_exact(&mut record).unwrap();
        parse(&record)
    });
    (url, reading)
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    const fn take(&mut self, len: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(len);
        self.0 = rest;
        head
    }

    fn u8(&mut self) -> usize {
        usize::from(self.take(1)[0])
    }

    const fn u16(&mut self) -> u16 {
        let pair = self.take(2);
        u16::from_be_bytes([pair[0], pair[1]])
    }

    fn block(&mut self) -> Self {
        let len = usize::from(self.u16());
        Self(self.take(len))
    }
}

fn parse(record: &[u8]) -> Offer {
    let mut hello = Bytes(record);
    hello.take(4 + 2 + 32);
    let session = hello.u8();
    hello.take(session);
    hello.block();
    let compression = hello.u8();
    hello.take(compression);

    let mut offer = Offer::default();
    let mut extensions = hello.block();
    while !extensions.0.is_empty() {
        let kind = extensions.u16();
        let mut body = extensions.block();
        if kind == SUPPORTED_GROUPS {
            let mut groups = body.block();
            while !groups.0.is_empty() {
                offer.groups.push(groups.u16());
            }
        } else if kind == KEY_SHARE {
            let mut shares = body.block();
            while !shares.0.is_empty() {
                offer.key_shares.push(shares.u16());
                shares.block();
            }
        }
    }
    offer
}

#[tokio::test]
async fn the_aws_sdk_prefers_post_quantum_with_a_classical_fallback() {
    let (url, reading) = listen();
    let config = aws_config::defaults(BehaviorVersion::latest())
        .region(Region::new("ap-northeast-2"))
        .credentials_provider(Credentials::new("id", "key", None, None, "test"))
        .endpoint_url(url)
        .load()
        .await;
    let sts = aws_sdk_sts::Client::new(&config);
    assert!(sts.get_caller_identity().send().await.is_err());

    let offer = reading.join().unwrap();
    assert_eq!(offer.groups.first(), Some(&X25519_MLKEM768), "{offer:?}");
    assert_eq!(
        offer.key_shares.first(),
        Some(&X25519_MLKEM768),
        "{offer:?}"
    );
    assert!(offer.groups.contains(&X25519), "{offer:?}");
}
