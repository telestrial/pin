//! Whether a channel this identity does not own is gone, from what one read of it saw.
//!
//! Nothing about a channel ever says "gone" for certain except its author's marker, and the
//! marker itself is a DHT record nobody keeps alive, so it lapses about two hours after the
//! delete. Everything else is read from what is still there:
//!
//! - **The author's directory, read now.** A directory that answers means an instance of the
//!   author ran within the last couple of hours, and a running instance re-signs every
//!   channel pointer it owns. A channel the directory lists exists. One it does not list is
//!   either deleted or no longer advertised, and either way cannot be read from here unless
//!   this identity holds its key some other way.
//! - **The pointer, against that directory.** A channel the directory lists whose pointer
//!   reads absent has LOST its pointer, as a freshly signed one sometimes is, and is kept.
//!   One the directory never lists — Secret, or advertised once and since withdrawn — whose
//!   pointer reads absent while the directory answers, at two reads at least a keep-alive
//!   apart, is gone: the author is running and is not re-signing it.
//! - **The object, against a pointer read now.** A current pointer names a current object,
//!   so that object missing from Sia at two reads at least an hour apart is gone. Never
//!   asked of a URL held from an earlier read, which keep-two reclaims two commits later.
//!
//! Anything else is undecided and kept. An author offline for good leaves their channels
//! undecided forever, which is the intended outcome: an old node that comes back finds
//! what was waiting for it.
//!
//! Pure, and over what the caller observed, so every reader that asks — mention pointers,
//! the pull loop, sightings, the feed — asks the same rule.

use serde::{Deserialize, Serialize};

/// How far apart two reads of an absent pointer must be before the absence counts: the
/// keep-alive's cadence, so a running author's instance re-signs in between.
pub const ABSENT_APART_SECS: i64 = 30 * 60;

/// How far apart two reads of a missing object must be before it counts. Provisional: long
/// enough that an indexer hiccup does not read as a deletion.
pub const MISSING_APART_SECS: i64 = 60 * 60;

/// What the pointer read came to, before any held URL stood in for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerSeen {
    /// The author marked it deleted.
    Deleted,
    /// The pointer named a URL, now.
    Current,
    /// Somebody answered and nothing was published.
    Absent,
    /// Nobody answered.
    Unknown,
}

/// What the author's directory, read now, said about the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectorySeen {
    /// Read now, and the channel is in it.
    Lists,
    /// Read now, and the channel is not in it.
    Omits,
    /// Not read now: nobody answered, or nothing asked.
    NotRead,
}

/// What one read of a channel saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub pointer: PointerSeen,
    pub directory: DirectorySeen,
    /// This identity holds the channel's key from somewhere other than the directory — a
    /// watch or a membership — so the directory not listing it does not stop the read.
    pub key_elsewhere: bool,
    /// The object a CURRENT pointer named came back missing from Sia. Meaningless on any
    /// other pointer.
    pub object_missing: bool,
}

/// What earlier reads saw that one read cannot: when a suspicious state was first seen.
/// Written beside whatever the caller keeps for the channel, and moved only when it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    /// When the pointer was first read absent while the directory answered without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent_since: Option<i64>,
    /// When a current pointer's object was first read missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_since: Option<i64>,
}

impl Watch {
    /// Nothing suspicious seen.
    pub fn is_clear(&self) -> bool {
        self == &Watch::default()
    }
}

/// Why a channel is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The author's marker.
    Deleted,
    /// Not in the author's directory, read now, and no key held otherwise.
    Unadvertised,
    /// Never listed, and its pointer absent while its author is running.
    Unpublished,
    /// A current pointer's object missing from Sia.
    ObjectMissing,
}

/// What the read settles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Gone, for this reason. Keep what is held as dormant; never delete it.
    Gone(Why),
    /// There: the pointer named an object that was not missing.
    There,
    /// Not settled. Keep the watch and read again later.
    Undecided(Watch),
}

/// Judge one read of a channel against what earlier reads saw, at `now` (Unix seconds).
pub fn judge(seen: Seen, watch: &Watch, now: i64) -> Verdict {
    if seen.pointer == PointerSeen::Deleted {
        return Verdict::Gone(Why::Deleted);
    }
    if seen.directory == DirectorySeen::Omits && !seen.key_elsewhere {
        return Verdict::Gone(Why::Unadvertised);
    }
    let held = |since: Option<i64>, apart: i64| match since {
        Some(at) if now - at >= apart => (true, Some(at)),
        Some(at) => (false, Some(at)),
        None => (false, Some(now)),
    };
    match seen.pointer {
        PointerSeen::Current if seen.object_missing => {
            match held(watch.missing_since, MISSING_APART_SECS) {
                (true, _) => Verdict::Gone(Why::ObjectMissing),
                (false, since) => Verdict::Undecided(Watch {
                    absent_since: None,
                    missing_since: since,
                }),
            }
        }
        PointerSeen::Current => Verdict::There,
        // Absent while the author runs and has never listed it: the one case the directory
        // cannot answer for.
        PointerSeen::Absent if seen.directory == DirectorySeen::Omits => {
            match held(watch.absent_since, ABSENT_APART_SECS) {
                (true, _) => Verdict::Gone(Why::Unpublished),
                (false, since) => Verdict::Undecided(Watch {
                    absent_since: since,
                    missing_since: None,
                }),
            }
        }
        // Listed with its pointer lost, or absent with nobody to say the author is running:
        // an absence counts only between reads that both found the author running.
        PointerSeen::Absent => Verdict::Undecided(Watch {
            absent_since: None,
            ..watch.clone()
        }),
        // Nobody answered: nothing seen, so nothing moves.
        PointerSeen::Unknown | PointerSeen::Deleted => Verdict::Undecided(watch.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_000_000;

    fn seen(pointer: PointerSeen, directory: DirectorySeen) -> Seen {
        Seen {
            pointer,
            directory,
            key_elsewhere: false,
            object_missing: false,
        }
    }

    fn secret(pointer: PointerSeen, directory: DirectorySeen) -> Seen {
        Seen {
            key_elsewhere: true,
            ..seen(pointer, directory)
        }
    }

    #[test]
    fn the_marker_is_gone_whatever_else_was_seen() {
        for directory in [
            DirectorySeen::Lists,
            DirectorySeen::Omits,
            DirectorySeen::NotRead,
        ] {
            assert_eq!(
                judge(seen(PointerSeen::Deleted, directory), &Watch::default(), T),
                Verdict::Gone(Why::Deleted)
            );
        }
    }

    #[test]
    fn a_channel_missing_from_a_directory_read_now_is_gone_unless_its_key_is_held() {
        let s = seen(PointerSeen::Unknown, DirectorySeen::Omits);
        assert_eq!(
            judge(s, &Watch::default(), T),
            Verdict::Gone(Why::Unadvertised)
        );
        assert!(matches!(
            judge(
                secret(PointerSeen::Unknown, DirectorySeen::Omits),
                &Watch::default(),
                T
            ),
            Verdict::Undecided(_)
        ));
    }

    #[test]
    fn a_listed_channel_with_its_pointer_absent_lost_the_pointer() {
        let watch = Watch {
            absent_since: Some(T - 10 * ABSENT_APART_SECS),
            missing_since: None,
        };
        assert_eq!(
            judge(seen(PointerSeen::Absent, DirectorySeen::Lists), &watch, T),
            Verdict::Undecided(Watch::default())
        );
    }

    #[test]
    fn an_unlisted_channel_absent_twice_a_keep_alive_apart_while_its_author_runs_is_gone() {
        let s = secret(PointerSeen::Absent, DirectorySeen::Omits);
        let first = judge(s, &Watch::default(), T);
        let Verdict::Undecided(watch) = first else {
            panic!("{first:?}");
        };
        assert_eq!(watch.absent_since, Some(T));
        assert!(matches!(
            judge(s, &watch, T + ABSENT_APART_SECS - 1),
            Verdict::Undecided(w) if w.absent_since == Some(T)
        ));
        assert_eq!(
            judge(s, &watch, T + ABSENT_APART_SECS),
            Verdict::Gone(Why::Unpublished)
        );
    }

    #[test]
    fn an_absence_with_nobody_to_say_the_author_runs_starts_the_count_over() {
        let watch = Watch {
            absent_since: Some(T),
            missing_since: None,
        };
        let between = judge(
            secret(PointerSeen::Absent, DirectorySeen::NotRead),
            &watch,
            T + 10,
        );
        assert_eq!(between, Verdict::Undecided(Watch::default()));
    }

    #[test]
    fn nobody_answering_moves_nothing() {
        let watch = Watch {
            absent_since: Some(T),
            missing_since: Some(T),
        };
        assert_eq!(
            judge(
                secret(PointerSeen::Unknown, DirectorySeen::Lists),
                &watch,
                T + 99_999
            ),
            Verdict::Undecided(watch)
        );
    }

    #[test]
    fn a_current_pointers_object_missing_an_hour_apart_is_gone() {
        let s = Seen {
            object_missing: true,
            ..seen(PointerSeen::Current, DirectorySeen::NotRead)
        };
        let Verdict::Undecided(watch) = judge(s, &Watch::default(), T) else {
            panic!("first read decides nothing");
        };
        assert_eq!(watch.missing_since, Some(T));
        assert!(matches!(
            judge(s, &watch, T + MISSING_APART_SECS - 1),
            Verdict::Undecided(_)
        ));
        assert_eq!(
            judge(s, &watch, T + MISSING_APART_SECS),
            Verdict::Gone(Why::ObjectMissing)
        );
    }

    #[test]
    fn a_current_pointer_whose_object_is_there_is_there() {
        let watch = Watch {
            absent_since: Some(T),
            missing_since: Some(T),
        };
        assert_eq!(
            judge(
                seen(PointerSeen::Current, DirectorySeen::NotRead),
                &watch,
                T
            ),
            Verdict::There
        );
    }
}
