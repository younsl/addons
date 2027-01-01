//! The key exchange every TLS client of the binaries offers.

use rustls::NamedGroup;
use rustls::crypto::{CryptoProvider, aws_lc_rs};

/// A hybrid of X25519 and ML-KEM-768, safe as long as either one holds.
pub const PREFERRED: NamedGroup = NamedGroup::X25519MLKEM768;

/// Makes every client offer [`PREFERRED`] first. A peer without it picks a
/// classical group from the same offer.
pub fn install() {
    let _ = provider().install_default();
}

fn provider() -> CryptoProvider {
    let mut provider = aws_lc_rs::default_provider();
    provider.kx_groups.retain(|group| group.name() != PREFERRED);
    provider
        .kx_groups
        .insert(0, aws_lc_rs::kx_group::X25519MLKEM768);
    provider
}

/// The group the installed provider offers first.
#[must_use]
pub fn first_group() -> Option<NamedGroup> {
    CryptoProvider::get_default()?
        .kx_groups
        .first()
        .map(|group| group.name())
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use std::io::Read as _;
    use std::net::TcpListener;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use rustls::NamedGroup;

    const SUPPORTED_GROUPS: u16 = 10;
    const KEY_SHARE: u16 = 51;

    #[derive(Debug, Default)]
    pub struct Offer {
        pub groups: Vec<NamedGroup>,
        pub key_shares: Vec<NamedGroup>,
    }

    impl Offer {
        /// # Panics
        ///
        /// When the client does not prefer the hybrid, or has no classical fallback.
        pub fn assert_prefers_post_quantum(&self) {
            assert_eq!(self.groups.first(), Some(&super::PREFERRED), "{self:?}");
            assert_eq!(self.key_shares.first(), Some(&super::PREFERRED), "{self:?}");
            assert!(self.groups.contains(&NamedGroup::X25519), "{self:?}");
        }
    }

    /// Listens on a loopback port and reads the `ClientHello` of the first
    /// connection, then hangs up.
    ///
    /// # Panics
    ///
    /// When no loopback port can be opened. The thread panics without a `ClientHello`.
    #[must_use]
    pub fn listen() -> (String, JoinHandle<Offer>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let url = format!("https://{}", listener.local_addr().expect("local address"));
        let reading = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("set the read timeout");
            let mut header = [0; 5];
            stream.read_exact(&mut header).expect("a TLS record");
            let mut record = vec![0; usize::from(u16::from_be_bytes([header[3], header[4]]))];
            stream.read_exact(&mut record).expect("a ClientHello");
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
                    offer.groups.push(groups.u16().into());
                }
            } else if kind == KEY_SHARE {
                let mut shares = body.block();
                while !shares.0.is_empty() {
                    offer.key_shares.push(shares.u16().into());
                    shares.block();
                }
            }
        }
        offer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hybrid_comes_first_once_and_classical_groups_stay() {
        let groups: Vec<_> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups[0], PREFERRED);
        assert_eq!(groups.iter().filter(|g| **g == PREFERRED).count(), 1);
        assert!(groups.contains(&NamedGroup::X25519));
        assert!(groups.contains(&NamedGroup::secp256r1));
    }

    #[test]
    fn the_first_group_is_read_from_the_installed_provider() {
        install();
        assert_eq!(first_group(), Some(PREFERRED));
    }

    #[tokio::test]
    async fn the_kubernetes_client_prefers_post_quantum() {
        install();
        let (url, reading) = testing::listen();
        let config = kube::Config::new(url.parse().unwrap());
        let client = kube::Client::try_from(config).unwrap();
        assert!(client.apiserver_version().await.is_err());
        reading.join().unwrap().assert_prefers_post_quantum();
    }
}
