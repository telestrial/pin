//! What this identity has deleted from its doc, remembered on this device until the doc's
//! durable copy no longer holds it.
//!
//! A TAB'S DOC IS NOT DURABLE: it is a fresh store each session, put back from the Sia
//! snapshot at boot, and the snapshot that makes a deletion durable is taken seconds after
//! it. A tab closed in between leaves a snapshot still holding the record, and the boot
//! restore then puts it back — an unlike becomes a like again, an unfollow a follow, a
//! finished command runs again, and nothing is left that knows otherwise. Only the delete
//! knew, so it is remembered here, BEFORE the delete, and the restore leaves what is
//! remembered alone. It is forgotten once a snapshot without it has been uploaded, which
//! is the one moment nothing could put it back.
//!
//! Kept in a note beside the staged files (`Staging::write_note`), because the doc is the
//! thing it has to outlive: a ledger inside the doc would be restored, lost and resurrected
//! by the very mechanism it guards against.
//!
//! ONLY WHERE THE DOC IS NOT DURABLE. The desktop's doc is a file that survives a restart,
//! so a record deleted there is gone for good and nothing installs a ledger for it — a
//! physical difference between the stores, not a tier of device.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crate::staging::Staging;

/// This identity's deletions not yet out of the durable copy, by address `collection/rkey`
/// — the doc's own spelling, as the snapshot and the restore write it.
pub struct Withdrawn {
    staging: Arc<Staging>,
    note: String,
    held: async_lock::Mutex<BTreeSet<String>>,
}

impl Withdrawn {
    /// The ledger for `author`'s doc, as the store holds it. A note that will not read is
    /// read as empty: the restore then puts back as much as it did before any of this.
    pub async fn open(staging: Arc<Staging>, author: &iroh_docs::AuthorId) -> Self {
        let note = format!("withdrawn-{}", author.fmt_short());
        let held = match staging.read_note(&note).await {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Ok(None) => BTreeSet::new(),
            Err(e) => {
                log::warn!("curator withdrawn: not read: {e}");
                BTreeSet::new()
            }
        };
        Withdrawn {
            staging,
            note,
            held: async_lock::Mutex::new(held),
        }
    }

    /// Remember an address, before it is deleted.
    pub async fn remember(&self, address: String) -> Result<(), String> {
        let mut held = self.held.lock().await;
        if held.insert(address) {
            self.write(&held).await?;
        }
        Ok(())
    }

    /// Every address remembered.
    pub async fn addresses(&self) -> BTreeSet<String> {
        self.held.lock().await.clone()
    }

    /// Forget every remembered address the doc does not hold, now that a durable copy of it
    /// has been made: that copy cannot put them back.
    pub async fn forget_absent(&self, doc_holds: &std::collections::HashSet<String>) {
        let mut held = self.held.lock().await;
        let before = held.len();
        held.retain(|a| doc_holds.contains(a));
        if held.len() != before {
            if let Err(e) = self.write(&held).await {
                log::warn!("curator withdrawn: not written: {e}");
            }
        }
    }

    /// Forget these addresses: the restore read the whole snapshot and they were not in it.
    pub async fn forget(&self, addresses: &[String]) {
        let mut held = self.held.lock().await;
        let before = held.len();
        for a in addresses {
            held.remove(a);
        }
        if held.len() != before {
            if let Err(e) = self.write(&held).await {
                log::warn!("curator withdrawn: not written: {e}");
            }
        }
    }

    async fn write(&self, held: &BTreeSet<String>) -> Result<(), String> {
        let bytes = serde_json::to_vec(held).map_err(|e| format!("encode withdrawn: {e}"))?;
        self.staging.write_note(&self.note, &bytes).await
    }
}

thread_local! {
    /// The ledger installed for each author's doc on this thread. A tab is one thread, and
    /// only a tab installs one.
    static LEDGERS: RefCell<HashMap<iroh_docs::AuthorId, Arc<Withdrawn>>> =
        RefCell::new(HashMap::new());
}

/// Keep a ledger for `author`'s doc: every delete of one of its records is remembered
/// first (`crate::delete_record`).
pub fn install(author: iroh_docs::AuthorId, ledger: Withdrawn) {
    LEDGERS.with(|l| l.borrow_mut().insert(author, Arc::new(ledger)));
}

/// The ledger for `author`'s doc, where one is kept.
pub fn ledger(author: &iroh_docs::AuthorId) -> Option<Arc<Withdrawn>> {
    LEDGERS.with(|l| l.borrow().get(author).cloned())
}

/// A record's address, as the ledger holds it.
pub fn address(collection: &str, rkey: &str) -> String {
    format!("{collection}/{rkey}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    #[tokio::test]
    async fn a_delete_is_remembered_before_it_lands_and_forgotten_once_a_snapshot_lacks_it() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let staging = Arc::new(Staging::memory());
        install(
            me.author_id,
            Withdrawn::open(staging.clone(), &me.author_id).await,
        );
        crate::write_record(&me.doc, me.author_id, "endorse", "a", b"x".to_vec())
            .await
            .unwrap();
        crate::delete_record(&me.doc, me.author_id, "endorse", "a")
            .await
            .unwrap();
        let ledger = ledger(&me.author_id).unwrap();
        assert_eq!(
            ledger.addresses().await,
            BTreeSet::from(["endorse/a".to_string()])
        );
        // Kept on the device, so a new session finds it.
        let reopened = Withdrawn::open(staging.clone(), &me.author_id).await;
        assert_eq!(reopened.addresses().await.len(), 1);

        // A durable copy that still holds it forgets nothing; one without it forgets it.
        ledger
            .forget_absent(&std::collections::HashSet::from(["endorse/a".to_string()]))
            .await;
        assert_eq!(ledger.addresses().await.len(), 1);
        ledger.forget_absent(&Default::default()).await;
        assert!(ledger.addresses().await.is_empty());
        let reopened = Withdrawn::open(staging, &me.author_id).await;
        assert!(
            reopened.addresses().await.is_empty(),
            "the note says so too"
        );
    }

    #[tokio::test]
    async fn a_doc_with_no_ledger_deletes_without_one() {
        let world = World::new();
        let me = Identity::new(&world, 2).await;
        crate::delete_record(&me.doc, me.author_id, "endorse", "a")
            .await
            .unwrap();
        assert!(ledger(&me.author_id).is_none());
    }
}
