//! Deleting everything this identity holds on Sia: the account reset.
//!
//! Every durable thing an identity has — channel manifests, posts and files, the directory,
//! the snapshot — is a Sia object in its own scope, so emptying the scope is the reset.
//! DHT records are not deleted; they lapse once nothing re-signs them.
//!
//! DONE MEANS THE SCOPE READS EMPTY. The caller signs the person out on success, so this
//! answers success only after a listing taken AFTER the deletes finds nothing — an object
//! uploaded meanwhile (a loop still running, another device) is deleted on the next round
//! rather than left behind. Anything still there after the last round is an error naming
//! how many, and the caller stops there.

use std::future::Future;

/// Rounds of list-then-delete before giving up. Provisional: a round covers a delete that
/// failed once and an object uploaded during the one before; three is a guess at enough.
const ROUNDS: usize = 3;

/// What a reset deletes from.
pub trait Scope {
    /// Every object id currently in the scope.
    fn list(&self) -> impl Future<Output = Result<Vec<String>, String>>;
    /// Delete one object. An object already gone counts as deleted.
    fn delete(&self, id: &str) -> impl Future<Output = Result<(), String>>;
    /// Release the slabs the deletes emptied.
    fn prune(&self) -> impl Future<Output = Result<(), String>>;
}

impl Scope for pin_sia::Session {
    async fn list(&self) -> Result<Vec<String>, String> {
        Ok(self
            .list_pinned_objects()
            .await?
            .into_iter()
            .map(|o| o.id)
            .collect())
    }
    async fn delete(&self, id: &str) -> Result<(), String> {
        self.delete_object(id).await
    }
    async fn prune(&self) -> Result<(), String> {
        self.prune_slabs().await
    }
}

/// Empty the scope: delete every object, list again, repeat until a listing is empty, then
/// prune. Answers how many objects were deleted.
pub async fn wipe(scope: &impl Scope) -> Result<usize, String> {
    let mut deleted = 0;
    for _ in 0..ROUNDS {
        let ids = scope.list().await?;
        if ids.is_empty() {
            scope.prune().await?;
            return Ok(deleted);
        }
        for id in &ids {
            match scope.delete(id).await {
                Ok(()) => deleted += 1,
                Err(e) => log::warn!("curator reset: {id}: {e}"),
            }
        }
    }
    let left = scope.list().await?.len();
    if left == 0 {
        scope.prune().await?;
        return Ok(deleted);
    }
    Err(format!(
        "{left} object(s) could not be deleted from Sia; nothing on this device was cleared"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct FakeScope {
        held: RefCell<BTreeSet<String>>,
        /// Ids whose delete fails this many more times.
        failing: RefCell<std::collections::BTreeMap<String, usize>>,
        /// Ids that appear after the first listing, as an upload landing mid-reset would.
        arriving: RefCell<Vec<String>>,
        listed: RefCell<usize>,
        pruned: RefCell<usize>,
        prune_fails: bool,
    }

    impl FakeScope {
        fn holding(ids: &[&str]) -> Self {
            let s = Self::default();
            s.held.replace(ids.iter().map(|i| i.to_string()).collect());
            s
        }
    }

    impl Scope for FakeScope {
        async fn list(&self) -> Result<Vec<String>, String> {
            *self.listed.borrow_mut() += 1;
            if *self.listed.borrow() == 2 {
                for id in self.arriving.borrow_mut().drain(..) {
                    self.held.borrow_mut().insert(id);
                }
            }
            Ok(self.held.borrow().iter().cloned().collect())
        }
        async fn delete(&self, id: &str) -> Result<(), String> {
            if let Some(n) = self.failing.borrow_mut().get_mut(id) {
                if *n > 0 {
                    *n -= 1;
                    return Err("host unreachable".into());
                }
            }
            self.held.borrow_mut().remove(id);
            Ok(())
        }
        async fn prune(&self) -> Result<(), String> {
            *self.pruned.borrow_mut() += 1;
            if self.prune_fails {
                return Err("prune: indexer down".into());
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn every_object_is_deleted_and_the_slabs_pruned() {
        let scope = FakeScope::holding(&["a", "b", "c"]);
        assert_eq!(wipe(&scope).await, Ok(3));
        assert!(scope.held.borrow().is_empty());
        assert_eq!(*scope.pruned.borrow(), 1);
    }

    #[tokio::test]
    async fn an_empty_scope_is_done_at_once() {
        let scope = FakeScope::default();
        assert_eq!(wipe(&scope).await, Ok(0));
        assert_eq!(*scope.pruned.borrow(), 1);
    }

    #[tokio::test]
    async fn a_delete_that_fails_once_is_tried_again() {
        let scope = FakeScope::holding(&["a", "b"]);
        scope.failing.borrow_mut().insert("b".into(), 1);
        assert_eq!(wipe(&scope).await, Ok(2));
        assert!(scope.held.borrow().is_empty());
    }

    #[tokio::test]
    async fn an_object_uploaded_during_the_reset_is_deleted_too() {
        let scope = FakeScope::holding(&["a"]);
        scope.arriving.borrow_mut().push("late".into());
        assert_eq!(wipe(&scope).await, Ok(2));
        assert!(scope.held.borrow().is_empty());
    }

    #[tokio::test]
    async fn an_object_that_will_not_delete_is_an_error() {
        let scope = FakeScope::holding(&["a", "stuck"]);
        scope
            .failing
            .borrow_mut()
            .insert("stuck".into(), usize::MAX);
        let e = wipe(&scope).await.unwrap_err();
        assert!(e.starts_with("1 object(s) could not be deleted"), "{e}");
        assert_eq!(*scope.pruned.borrow(), 0);
    }

    #[tokio::test]
    async fn a_prune_that_fails_is_an_error() {
        let scope = FakeScope {
            prune_fails: true,
            ..FakeScope::holding(&["a"])
        };
        assert!(wipe(&scope).await.is_err());
    }
}
