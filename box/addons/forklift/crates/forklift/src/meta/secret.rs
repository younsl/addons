//! Secrets the server generates for itself and keeps in the metadata store.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use forklift_metadb::{Connection, params};

use super::time::now_rfc3339;
use super::{Error, Result, Store};

const SESSION_SECRET: &str = "session";
const SESSION_SECRET_BYTES: usize = 32;

impl Store {
    /// Loads the session cookie signing key, generating it on first use, and
    /// keeps it for [`Store::cached_session_secret`]. Once loaded, a snapshot
    /// swap loads the key of the new database too, so a promoted standby signs
    /// with the key of the leader it replaces.
    pub async fn load_session_secret(&self) -> Result<Arc<Vec<u8>>> {
        let key = Arc::new(self.write(session_secret).await?);
        self.session_secret.store(Some(Arc::clone(&key)));
        Ok(key)
    }

    /// The key [`Store::load_session_secret`] loaded, `None` before that.
    pub fn cached_session_secret(&self) -> Option<Arc<Vec<u8>>> {
        self.session_secret.load_full()
    }

    pub(super) async fn reload_session_secret(&self) -> Result<()> {
        if self.session_secret.load().is_some() {
            self.load_session_secret().await?;
        }
        Ok(())
    }
}

/// Reads the stored key and inserts one only when there is none, so pods that
/// start together keep whichever key was written first.
fn session_secret(conn: &mut Connection) -> Result<Vec<u8>> {
    if let Some(key) = read_secret(conn)? {
        return Ok(key);
    }
    let mut key = vec![0u8; SESSION_SECRET_BYTES];
    rand::fill(&mut key[..]);
    conn.execute(
        "INSERT INTO instance_secrets(name, value, created_at) VALUES(?, ?, ?)
         ON CONFLICT(name) DO NOTHING",
        params![SESSION_SECRET, URL_SAFE_NO_PAD.encode(&key), now_rfc3339()],
    )
    .map_err(|e| Error::sqlite("insert session secret", e))?;
    read_secret(conn)?.ok_or_else(|| Error::Other("session secret missing after insert".into()))
}

fn read_secret(conn: &Connection) -> Result<Option<Vec<u8>>> {
    let res = conn.query_row(
        "SELECT value FROM instance_secrets WHERE name = ?",
        params![SESSION_SECRET],
        |r| r.get::<_, String>(0),
    );
    let value = match res {
        Ok(value) => value,
        Err(forklift_metadb::Error::QueryReturnedNoRows) => return Ok(None),
        Err(e) => return Err(Error::sqlite("read session secret", e)),
    };
    let key = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|e| Error::Other(format!("decode session secret: {e}")))?;
    if key.is_empty() {
        return Err(Error::Other("stored session secret is empty".into()));
    }
    Ok(Some(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn generates_once_and_keeps_the_key() {
        let (store, _dir) = Store::open_temp().await.unwrap();
        assert!(store.cached_session_secret().is_none());
        let first = store.load_session_secret().await.unwrap();
        assert_eq!(first.len(), SESSION_SECRET_BYTES);
        assert_eq!(store.cached_session_secret().as_deref(), Some(&*first));
        let again = store.load_session_secret().await.unwrap();
        assert_eq!(again, first);
    }

    #[tokio::test]
    async fn stores_opened_on_one_database_share_the_key() {
        let (store, dir) = Store::open_temp().await.unwrap();
        if store.is_postgres() {
            return;
        }
        let key = store.load_session_secret().await.unwrap();
        let other = Store::open(dir.path().join("forklift.db")).await.unwrap();
        assert_eq!(other.load_session_secret().await.unwrap(), key);
    }

    #[tokio::test]
    async fn snapshot_swap_loads_the_key_of_the_new_database() {
        let (leader, leader_dir) = Store::open_temp().await.unwrap();
        if leader.is_postgres() {
            return;
        }
        let leader_key = leader.load_session_secret().await.unwrap();
        let snap = leader_dir.path().join("snap.db");
        leader.snapshot(&snap).await.unwrap();

        let (standby, _standby_dir) = Store::open_temp().await.unwrap();
        let standby_key = standby.load_session_secret().await.unwrap();
        assert_ne!(standby_key, leader_key);
        standby.swap_from_snapshot(&snap).await.unwrap();
        assert_eq!(standby.cached_session_secret(), Some(leader_key));
    }

    #[tokio::test]
    async fn snapshot_swap_leaves_an_unloaded_key_unloaded() {
        let (leader, leader_dir) = Store::open_temp().await.unwrap();
        if leader.is_postgres() {
            return;
        }
        let snap = leader_dir.path().join("snap.db");
        leader.snapshot(&snap).await.unwrap();
        let (standby, _standby_dir) = Store::open_temp().await.unwrap();
        standby.swap_from_snapshot(&snap).await.unwrap();
        assert!(standby.cached_session_secret().is_none());
    }
}
