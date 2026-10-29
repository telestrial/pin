//! Content fingerprinting, the channel key's own encodings, and the encrypted-blob
//! envelope.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use sha2::{Digest, Sha256};

const CID_VERSION_1: u8 = 0x01;
const CODEC_RAW: u8 = 0x55;
const MULTIHASH_SHA2_256: u8 = 0x12;
const SHA256_DIGEST_LEN: u8 = 0x20;

const BASE32_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// RFC 4648 base32, lowercase, unpadded.
///
/// Hand-rolled rather than pulled from a crate: it is fifteen lines, it is pinned by
/// the CID vectors below, and the alphabet has to stay exactly this one — a dependency
/// that quietly upper-cased or padded would change every cache key in the app.
fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut value: u32 = 0;
    let mut bits: u32 = 0;
    for &b in bytes {
        value = (value << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(BASE32_ALPHABET[((value >> (bits - 5)) & 0x1f) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(BASE32_ALPHABET[((value << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

/// A plaintext content fingerprint, formatted as a CIDv1 with the raw codec and
/// SHA-256.
///
/// It is a hash of the PLAINTEXT, which is the whole point: Sia URLs already
/// content-address the *ciphertext*, so they change on every re-encryption, and a
/// cache keyed on them is invalidated by a repack that changed nothing a reader can
/// see. This survives that, and survives a change of access regime (K-encrypted
/// manifests today, public ones later, per-recipient envelopes later still — none of
/// which touch the plaintext).
///
/// Self-describing, so a future move to e.g. BLAKE3 emits a different multihash code
/// and every CID already written keeps parsing alongside it.
///
/// Layout: multibase 'b' + base32( 0x01 version | 0x55 raw | 0x12 sha2-256 | 0x20 len
/// | digest ).
pub fn content_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);

    let mut cid = Vec::with_capacity(4 + SHA256_DIGEST_LEN as usize);
    cid.push(CID_VERSION_1);
    cid.push(CODEC_RAW);
    cid.push(MULTIHASH_SHA2_256);
    cid.push(SHA256_DIGEST_LEN);
    cid.extend_from_slice(&digest);

    format!("b{}", base32_encode(&cid))
}

// --- the channel key and the identifier it implies ------------------------------
//
// A channel key K is the whole capability: it locates the channel (its pkarr locator
// key derives from K) and it decrypts the manifest. `channel_id` is the public name
// that falls out of it — derived, never stored as truth, so anyone holding K arrives at
// the same identifier without being told it.

/// How many bytes of SHA-256(K) the identifier keeps: 10, giving 16 base32 characters
/// and 80 bits of entropy. Collision-resistant for any realistic number of channels,
/// and short enough to read.
const CHANNEL_ID_HASH_BYTES: usize = 10;

/// A channel's public identifier, derived from its key.
///
/// Pin's own format, not a standard one — a truncated hash in a specific base32
/// alphabet — so both sides deriving it independently would be two chances to disagree
/// about the same channel's name. An author and a subscriber who disagreed here would
/// compute different identifiers from the same K and never find each other's channel.
pub fn channel_id(channel_key: &[u8; 32]) -> String {
    let digest = Sha256::digest(channel_key);
    base32_encode(&digest[..CHANNEL_ID_HASH_BYTES])
}

// --- the subject an engagement record names --------------------------------------

/// The separator between the two fields a subject is hashed from. Free and explicit:
/// a channel identifier is always sixteen characters today, so concatenation happens
/// to be unambiguous, but that is a property of the current width rather than of the
/// format.
const SUBJECT_SEPARATOR: u8 = 0x00;

/// The subject an engagement record names: a hash of the logical item, never the item's
/// coordinates.
///
/// Hashed rather than plain because the same subject has to work at every visibility
/// tier. For an unlisted channel the hash reveals nothing — a stranger sees that some
/// identity endorsed *something* — while the author, who holds K, can compute it and
/// match. So an unlisted channel gets an exact count with no leak of its existence, and
/// a public one carries plaintext coordinates alongside the hash instead of in place
/// of it.
///
/// Hashed over `(channelID, publishedAt)`, which is Pin's logical-post identity — the
/// pair drift detection, pins and repack already key on, deliberately preserved across
/// edits and across a repack that rewrote every URL. So an endorsement survives the
/// author fixing a typo, and *which version* it was made against is carried separately
/// by the record's `version` field.
///
/// The full digest, not the ten bytes `channel_id` keeps: nobody reads a subject, and a
/// collision here would silently merge two posts' counts.
pub fn engagement_subject(channel_id: &str, published_at: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(channel_id.as_bytes());
    hasher.update([SUBJECT_SEPARATOR]);
    hasher.update(published_at.as_bytes());
    base32_encode(&hasher.finalize())
}

/// The subject one ATTACHMENT of a post names — its own, not a share of the post's.
///
/// Separate because keeping an attachment alive is not keeping the post alive: the body
/// still dies with the author. Counting a partial custodian toward the post would
/// overstate the redundancy the number exists to report, so the file gets its own figure.
///
/// Scoped to the post, not to the bytes. Hashing the attachment's content hash ALONE
/// would name the bytes globally, so the same file attached to a public post and to an
/// unlisted one would share a subject — and since anyone holding those bytes can compute
/// it, a count on the public side would reveal the unlisted post's existence. Including
/// `channelID`, which derives from K, keeps it unmatchable without K exactly like a post
/// subject.
///
/// Identified by the attachment's content hash rather than its position or URL: removing
/// an attachment shifts every later index, and repack rewrites URLs, so either would
/// migrate a count onto the wrong file. The content hash is of the plaintext and survives
/// both. An attachment written before that field existed has none, and gets no subject —
/// better than a wrong one.
pub fn attachment_subject(channel_id: &str, published_at: &str, content_hash: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(channel_id.as_bytes());
    hasher.update([SUBJECT_SEPARATOR]);
    hasher.update(published_at.as_bytes());
    hasher.update([SUBJECT_SEPARATOR]);
    hasher.update(content_hash.as_bytes());
    base32_encode(&hasher.finalize())
}

/// The identity of one comment: a hash over who wrote it and when they say they did.
///
/// Three consumers and one derivation, which is the sign it sits on the right grain — it
/// ADDRESSES the record (in the commenter's own collection and in the host's log), it is
/// the SUBJECT of engagement on the comment, and it is the coordinate a repost portal
/// names. The same one-identity-three-consumers property `(channelID, publishedAt)` has
/// for a post.
///
/// Derived from the RECORD, never from where it was published, and that is the whole
/// point. A host integrates a comment into their own channel, so the tempting alternative
/// is to give it a coordinate there — but a host-assigned identity is a REASSIGNABLE one,
/// and re-integrating under a fresh coordinate would orphan every like on it. The same
/// power this codebase refused when it declined a `logicalID` for posts.
///
/// Domain-tagged, unlike the two above, because it takes the same NUMBER of fields with
/// the same separator: without the tag, `comment_subject(a, b)` and
/// `engagement_subject(a, b)` are the same digest, and two derivations that can collide
/// is exactly what the signing domains elsewhere in this codebase exist to prevent.
///
/// Not a secret, and unlike a post's subject it is not trying to be: it names a comment
/// whose author is in the clear in the record anyway. What it buys is a SEPARATOR-FREE
/// identifier of fixed length, which is what makes it safe to put in a key beside a
/// timestamp and a DID — both of which carry colons of their own.
pub fn comment_subject(actor: &str, created_at: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"comment");
    hasher.update([SUBJECT_SEPARATOR]);
    hasher.update(actor.as_bytes());
    hasher.update([SUBJECT_SEPARATOR]);
    hasher.update(created_at.as_bytes());
    base32_encode(&hasher.finalize())
}

/// SHA-256 of some bytes — for a digest that goes into a signature, where `content_hash`'s
/// CID encoding would only be ceremony.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Base64 (standard alphabet, padded) — the encoding used wherever bytes have to
/// travel through JSON that both implementations read.
///
/// Here rather than at each call site because it is a wire concern: the Curator writes
/// the doc snapshot and the frontend reads it, so an alphabet or padding disagreement
/// would be a data bug rather than an untidiness. Standard-and-padded is what
/// JavaScript's `btoa` produces, which is what the frontend has always written.
pub fn b64_encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// The inverse. `None` on anything that isn't valid base64.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    B64.decode(s).ok()
}

/// Read a channel key from the base64 form the settings record stores it in.
///
/// `None` covers both "not base64" and "not 32 bytes". The length check is the part
/// worth having: a short key would otherwise fail later and less clearly, somewhere
/// inside a cipher or a seed derivation.
pub fn channel_key_from_base64(b64: &str) -> Option<[u8; 32]> {
    B64.decode(b64).ok()?.try_into().ok()
}

/// Write a channel key in the base64 form the settings record and subscribe URLs use.
pub fn channel_key_to_base64(channel_key: &[u8; 32]) -> String {
    B64.encode(channel_key)
}

// --- the encrypted-blob envelope ----------------------------------------------
//
// AES-256-GCM. Layout, base64-encoded (standard alphabet, padded):
//
//     1-byte version | 12-byte nonce | ciphertext-with-16-byte-tag
//
// This format is NOT ours to change: there are channel manifests already sealed this
// way on Sia and settings snapshots alongside them, all written by the Web Crypto
// implementation this replaces. Reading them back is the whole requirement, which is
// why the tests below decrypt a blob captured from that implementation rather than
// merely round-tripping our own output.

const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const ENVELOPE_VERSION: u8 = 1;

fn cipher(key: &[u8; KEY_BYTES]) -> Aes256Gcm {
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))
}

/// Seal bytes under a 32-byte key, returning the base64 blob.
pub fn encrypt(key: &[u8; KEY_BYTES], plaintext: &[u8]) -> Result<String, String> {
    let sealed = seal_raw(key, plaintext)?;
    let mut blob = Vec::with_capacity(1 + sealed.len());
    blob.push(ENVELOPE_VERSION);
    blob.extend_from_slice(&sealed);
    Ok(B64.encode(blob))
}

/// How many bytes `encrypt` returns for a plaintext of `plaintext_len` bytes: the
/// version byte, nonce and tag added, then base64 with padding.
///
/// For a caller sizing what it uploads before sealing it — the snapshot fills a slab
/// against this, so a disagreement with `encrypt` would overfill one or waste it.
pub fn encrypted_len(plaintext_len: usize) -> usize {
    (1 + NONCE_BYTES + plaintext_len + TAG_BYTES).div_ceil(3) * 4
}

/// Open a base64 blob produced by `encrypt` — or by the Web Crypto implementation
/// that came before it, which is the case that matters.
pub fn decrypt(key: &[u8; KEY_BYTES], blob_b64: &str) -> Result<Vec<u8>, String> {
    let blob = B64
        .decode(blob_b64.as_bytes())
        .map_err(|e| format!("base64: {e}"))?;
    if blob.len() < 1 + NONCE_BYTES + TAG_BYTES {
        return Err("blob too short to hold version + nonce + tag".into());
    }
    if blob[0] != ENVELOPE_VERSION {
        return Err(format!(
            "unsupported encryption version (got {}, expected {ENVELOPE_VERSION})",
            blob[0]
        ));
    }
    open_raw(key, &blob[1..])
}

/// Seal bytes under a 32-byte key with no version byte and no encoding: `nonce |
/// ciphertext-with-tag`.
///
/// For a container that carries its own version and encodes once around several sealed
/// parts — a channel's published object holds two. Sealing each part through `encrypt`
/// would base64 a base64 string, which costs a third again on every read of a channel.
pub fn seal_raw(key: &[u8; KEY_BYTES], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; NONCE_BYTES];
    getrandom::fill(&mut nonce).map_err(|e| format!("nonce: {e}"))?;

    let sealed = cipher(key)
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: &[],
            },
        )
        .map_err(|_| "encrypt failed".to_string())?;

    let mut out = Vec::with_capacity(NONCE_BYTES + sealed.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// The inverse of `seal_raw`.
pub fn open_raw(key: &[u8; KEY_BYTES], sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < NONCE_BYTES + TAG_BYTES {
        return Err("sealed bytes too short to hold nonce + tag".into());
    }
    // Infallible after the length check above, which is what lets this copy rather
    // than carry a second error path for a case the guard already refused.
    let mut nonce = [0u8; NONCE_BYTES];
    nonce.copy_from_slice(&sealed[..NONCE_BYTES]);
    cipher(key)
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &sealed[NONCE_BYTES..],
                aad: &[],
            },
        )
        // A wrong key and a tampered blob are the same failure here, deliberately —
        // GCM authenticates, and distinguishing them would only leak which it was.
        .map_err(|_| "decrypt failed (wrong key or corrupt blob)".to_string())
}

// --- settings: a fixed-size padded blob ---------------------------------------
//
// The settings record is world-readable wherever it sits, so its ciphertext is padded
// to a constant size before sealing: length alone would otherwise leak how many
// channels and subscriptions it holds. Fixed padding leaks nothing at any pad size, so
// this one is chosen for headroom (~400+ entries against a friend-scale handful)
// rather than for secrecy.
//
// Padded plaintext: 4-byte big-endian payload length | payload | zero fill.

pub const SETTINGS_PAD_SIZE: usize = 128 * 1024;
const SETTINGS_LENGTH_HEADER_BYTES: usize = 4;

pub fn encrypt_settings(key: &[u8; KEY_BYTES], plaintext: &[u8]) -> Result<String, String> {
    if SETTINGS_LENGTH_HEADER_BYTES + plaintext.len() > SETTINGS_PAD_SIZE {
        // Loud on purpose. Silently truncating would corrupt someone's channel keys,
        // and silently growing the pad would leak the size it exists to hide.
        return Err(format!(
            "settings payload ({} B) exceeds the {SETTINGS_PAD_SIZE} B fixed pad",
            plaintext.len()
        ));
    }
    let mut padded = vec![0u8; SETTINGS_PAD_SIZE];
    padded[..SETTINGS_LENGTH_HEADER_BYTES].copy_from_slice(&(plaintext.len() as u32).to_be_bytes());
    padded[SETTINGS_LENGTH_HEADER_BYTES..SETTINGS_LENGTH_HEADER_BYTES + plaintext.len()]
        .copy_from_slice(plaintext);
    encrypt(key, &padded)
}

pub fn decrypt_settings(key: &[u8; KEY_BYTES], blob_b64: &str) -> Result<Vec<u8>, String> {
    let padded = decrypt(key, blob_b64)?;
    if padded.len() < SETTINGS_LENGTH_HEADER_BYTES {
        return Err("decrypted settings blob too short for its length header".into());
    }
    let len = u32::from_be_bytes([padded[0], padded[1], padded[2], padded[3]]) as usize;
    let end = SETTINGS_LENGTH_HEADER_BYTES + len;
    if end > padded.len() {
        return Err("settings length header exceeds blob size".into());
    }
    Ok(padded[SETTINGS_LENGTH_HEADER_BYTES..end].to_vec())
}

// --- sealed boxes: sealing to an identity's encryption key ----------------------
//
// An identity's encryption key is X25519, derived from its AppKey under its own domain and
// published beside its did:dht. It is never the signing key mapped across: one key doing
// both jobs is the reuse every protocol that has tried it has come to regret, and a second
// derivation costs nothing.
//
// A sealed box is anonymous: it names neither sender nor recipient. Layout, unencoded:
//
//     ephemeral public key (32) | nonce | ciphertext-with-tag
//
// The ephemeral key is fresh per box, and the box key is HKDF over the shared secret with
// both public keys in the `info`, so a box is bound to the recipient it was made for and
// cannot be re-pointed at another.

/// HKDF `info` prefix for a sealed box's key; the ephemeral and recipient public keys follow.
const SEALED_BOX_INFO: &[u8] = b"pin:sealed-box:v1";
const ENC_PUBLIC_BYTES: usize = 32;

/// An identity's X25519 public key, from the 32-byte seed its AppKey derives.
pub fn enc_public(seed: &[u8; 32]) -> [u8; ENC_PUBLIC_BYTES] {
    let secret = x25519_dalek::StaticSecret::from(*seed);
    *x25519_dalek::PublicKey::from(&secret).as_bytes()
}

fn box_key(shared: &[u8; 32], ephemeral: &[u8; 32], recipient: &[u8; 32]) -> [u8; KEY_BYTES] {
    let mut info = Vec::with_capacity(SEALED_BOX_INFO.len() + 64);
    info.extend_from_slice(SEALED_BOX_INFO);
    info.extend_from_slice(ephemeral);
    info.extend_from_slice(recipient);
    let mut key = [0u8; KEY_BYTES];
    hkdf::Hkdf::<Sha256>::new(None, shared)
        .expand(&info, &mut key)
        .expect("HKDF-SHA256 expand of 32 bytes is always valid");
    key
}

/// Seal bytes so that only the holder of `recipient`'s secret can open them.
///
/// Refuses a recipient key that would make the shared secret predictable — a low-order
/// point, the all-zero key among them — since a box sealed to one is readable by anyone.
pub fn seal_to(recipient: &[u8; ENC_PUBLIC_BYTES], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("ephemeral key: {e}"))?;
    let ephemeral = x25519_dalek::StaticSecret::from(seed);
    let ephemeral_public = *x25519_dalek::PublicKey::from(&ephemeral).as_bytes();
    let shared = ephemeral.diffie_hellman(&x25519_dalek::PublicKey::from(*recipient));
    if !shared.was_contributory() {
        return Err("recipient key is not a usable encryption key".into());
    }

    let key = box_key(shared.as_bytes(), &ephemeral_public, recipient);
    let sealed = seal_raw(&key, plaintext)?;
    let mut out = Vec::with_capacity(ENC_PUBLIC_BYTES + sealed.len());
    out.extend_from_slice(&ephemeral_public);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// The shared secret between this identity's encryption key and another's.
///
/// Static on both sides, so both parties compute the same value without anything being
/// sent: what a channel's author and a member derive the member's leaf key from. Refuses a
/// key that would make the secret predictable, as `seal_to` does.
pub fn enc_shared(
    seed: &[u8; 32],
    their_public: &[u8; ENC_PUBLIC_BYTES],
) -> Result<[u8; 32], String> {
    let secret = x25519_dalek::StaticSecret::from(*seed);
    let shared = secret.diffie_hellman(&x25519_dalek::PublicKey::from(*their_public));
    if !shared.was_contributory() {
        return Err("their key is not a usable encryption key".into());
    }
    Ok(*shared.as_bytes())
}

/// Fill a buffer with random bytes — for filler that has to be indistinguishable from
/// ciphertext.
pub fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    getrandom::fill(buf).map_err(|e| format!("random: {e}"))
}

/// The length `seal_raw` produces for a plaintext of `len` bytes.
pub const fn sealed_len(len: usize) -> usize {
    NONCE_BYTES + len + TAG_BYTES
}

/// Open a sealed box with the seed of the identity it was sealed to.
pub fn open_sealed(seed: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, String> {
    let (ephemeral, rest) = sealed
        .split_at_checked(ENC_PUBLIC_BYTES)
        .ok_or("sealed box too short to hold its ephemeral key")?;
    // Infallible: `split_at_checked` gave exactly ENC_PUBLIC_BYTES.
    let ephemeral: [u8; ENC_PUBLIC_BYTES] = ephemeral.try_into().unwrap();
    let secret = x25519_dalek::StaticSecret::from(*seed);
    let recipient = *x25519_dalek::PublicKey::from(&secret).as_bytes();
    let shared = secret.diffie_hellman(&x25519_dalek::PublicKey::from(ephemeral));
    if !shared.was_contributory() {
        return Err("sealed box carries an unusable ephemeral key".into());
    }
    open_raw(&box_key(shared.as_bytes(), &ephemeral, &recipient), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The same three fixtures the TypeScript implementation was locked to, so this
    // is a demonstrated match rather than a claimed one. They were captured against
    // multiformats' CIDv1-raw-sha256 output, so they also pin us to the ecosystem's
    // encoding and not merely to our own past behaviour.
    #[test]
    fn matches_the_captured_cid_vectors() {
        assert_eq!(
            content_hash(b""),
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
        );
        assert_eq!(
            content_hash(b"hello"),
            "bafkreibm6jg3ux5qumhcn2b3flc3tyu6dmlb4xa7u5bf44yegnrjhc4yeq"
        );
        assert_eq!(
            content_hash(b"hello world"),
            "bafkreifzjut3te2nhyekklss27nh3k72ysco7y32koao5eei66wof36n5e"
        );
    }

    #[test]
    fn is_a_59_char_base32_cid() {
        let cid = content_hash(b"hello");
        assert_eq!(cid.len(), 59);
        assert!(cid.starts_with('b'));
        assert!(cid[1..]
            .chars()
            .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
    }

    #[test]
    fn differs_by_input() {
        assert_ne!(content_hash(b"alpha"), content_hash(b"beta"));
    }

    // --- the channel key -------------------------------------------------------

    #[test]
    fn a_channel_id_matches_the_value_the_frontend_already_locks() {
        // The same regression lock the TypeScript suite asserts for the all-zeros key,
        // so both implementations are pinned to one value rather than each to itself.
        // Two sides disagreeing here would name the same channel differently and never
        // find each other's.
        assert_eq!(channel_id(&[0u8; 32]), "mzuhvlpymk6xo3ep");
    }

    #[test]
    fn a_channel_id_is_sixteen_lowercase_base32_characters() {
        let id = channel_id(&vector_key());
        assert_eq!(id.len(), 16);
        assert!(id
            .chars()
            .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
    }

    #[test]
    fn a_channel_id_is_deterministic_and_key_specific() {
        let mut other = vector_key();
        other[0] ^= 1;
        assert_eq!(channel_id(&vector_key()), channel_id(&vector_key()));
        assert_ne!(channel_id(&vector_key()), channel_id(&other));
    }

    #[test]
    fn a_channel_key_round_trips_through_its_stored_form() {
        let key = vector_key();
        assert_eq!(
            channel_key_from_base64(&channel_key_to_base64(&key)),
            Some(key)
        );
    }

    #[test]
    fn a_channel_key_that_is_the_wrong_length_or_not_base64_is_rejected() {
        // The length check is the part worth having — a 16-byte key is valid base64 and
        // would otherwise fail later, inside a cipher or a seed derivation.
        assert_eq!(channel_key_from_base64(&B64.encode([0u8; 16])), None);
        assert_eq!(channel_key_from_base64("not base64!!"), None);
    }

    // --- the engagement subject ------------------------------------------------

    // Cross-checked against an independent implementation (`hashlib.sha256` +
    // `base64.b32encode`, lowercased and unpadded) rather than against our own output.
    // There is no predecessor to capture from here, so an outside computation is the
    // nearest equivalent: it pins the separator, the digest width, and the alphabet, all
    // of which a reimplementation could get plausibly wrong while round-tripping itself.
    #[test]
    fn an_engagement_subject_matches_an_independently_computed_digest() {
        assert_eq!(
            engagement_subject("chan-one", "2026-08-11T12:00:00.000Z"),
            "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a"
        );
        assert_eq!(
            engagement_subject("", ""),
            "ny2axhh7wn5jrhffittlw6akfr4jahj7wm3tq5ufcgrqmf5puaoq"
        );
    }

    #[test]
    fn a_comment_subject_is_not_an_engagement_subject_over_the_same_strings() {
        // Both hash two fields with the same separator, so without the domain tag these
        // would be the same digest — and a comment id colliding with a post's subject
        // would merge a comment's engagement into the post's.
        assert_ne!(
            comment_subject("did:dht:alice", "2026-08-22T12:00:00.000Z"),
            engagement_subject("did:dht:alice", "2026-08-22T12:00:00.000Z")
        );
    }

    #[test]
    fn a_comment_subject_carries_no_separator_and_is_fixed_length() {
        // What it is FOR, beyond naming: it goes in a doc key next to a subject, where a
        // raw `createdAt` could not — an ISO timestamp is full of colons and the keys
        // either side of it split on colons.
        let id = comment_subject("did:dht:alice", "2026-08-22T12:00:00.000Z");
        assert_eq!(id.len(), 52);
        assert!(!id.contains(':'));
        assert!(id
            .chars()
            .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
    }

    #[test]
    fn a_comment_subject_separates_its_two_fields() {
        // Concatenating without the separator would make (actor "ab", when "c") and
        // (actor "a", when "bc") the same comment.
        assert_ne!(comment_subject("ab", "c"), comment_subject("a", "bc"));
    }

    #[test]
    fn an_engagement_subject_is_the_full_digest_in_the_same_alphabet() {
        // 52 characters, not the sixteen `channel_id` keeps: nobody reads a subject, and
        // a collision would merge two posts' counts.
        let s = engagement_subject("chan-one", "2026-08-11T12:00:00.000Z");
        assert_eq!(s.len(), 52);
        assert!(s
            .chars()
            .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
    }

    #[test]
    fn an_engagement_subject_distinguishes_both_of_its_fields() {
        let base = engagement_subject("chan-one", "2026-08-11T12:00:00.000Z");
        assert_eq!(
            engagement_subject("chan-two", "2026-08-11T12:00:00.000Z"),
            "gerhv5blqo6fvptvj76cefxofiogc4o6i4afobp4lltjyr2z6wja"
        );
        assert_ne!(
            base,
            engagement_subject("chan-two", "2026-08-11T12:00:00.000Z")
        );
        // A millisecond apart is two different posts — the pair is the logical identity,
        // so the timestamp is as load-bearing as the channel.
        assert_ne!(
            base,
            engagement_subject("chan-one", "2026-08-11T12:00:00.001Z")
        );
    }

    #[test]
    fn an_attachment_subject_matches_an_independently_computed_digest() {
        assert_eq!(
            attachment_subject("chan-one", "2026-08-11T12:00:00.000Z", "bafkreiattachment"),
            "wdrovjo2vqkdq5ntast2mcw6ttbobvsseua7knpjgk5phrielhiq"
        );
    }

    #[test]
    fn an_attachment_never_shares_its_posts_subject() {
        // The load-bearing separation: a file's count is its own. If these collided, a
        // partial custodian would be counted as a full one and the post's redundancy
        // figure would be an overstatement.
        let post = engagement_subject("chan-one", "2026-08-11T12:00:00.000Z");
        assert_ne!(
            post,
            attachment_subject("chan-one", "2026-08-11T12:00:00.000Z", "bafkreiattachment")
        );
        // Including the degenerate case: an empty hash still isn't the post, because the
        // separator is there either way. Callers skip an attachment with no content hash
        // rather than relying on this, but a collision here would be silent.
        assert_ne!(
            post,
            attachment_subject("chan-one", "2026-08-11T12:00:00.000Z", "")
        );
    }

    #[test]
    fn attachments_of_one_post_are_distinct_and_scoped_to_it() {
        let a = attachment_subject("chan-one", "2026-08-11T12:00:00.000Z", "bafkreione");
        let b = attachment_subject("chan-one", "2026-08-11T12:00:00.000Z", "bafkreitwo");
        assert_ne!(a, b);
        // Post-scoped, not byte-scoped. The same file attached to a different channel is a
        // different subject — which is what stops a public count revealing that the same
        // attachment exists in an unlisted channel.
        assert_ne!(
            a,
            attachment_subject("chan-two", "2026-08-11T12:00:00.000Z", "bafkreione")
        );
    }

    #[test]
    fn the_subject_separator_keeps_the_fields_apart() {
        // Without a separator these two would hash the same bytes and collide, which is
        // the whole reason for it — the current sixteen-character channel width makes
        // that impossible today, but the width is not the format.
        assert_ne!(
            engagement_subject("ab", "cd"),
            engagement_subject("abc", "d")
        );
    }

    // 0x00..0x1f — the key the vectors below were captured under.
    fn vector_key() -> [u8; KEY_BYTES] {
        let mut k = [0u8; KEY_BYTES];
        for (i, b) in k.iter_mut().enumerate() {
            *b = i as u8;
        }
        k
    }

    // THE test that matters. This blob was produced by the Web Crypto implementation
    // this crate replaces, so decrypting it proves the two agree on the version byte,
    // the nonce's position and length, where GCM's tag lives, and the base64 alphabet
    // and padding — every part of the format that a fresh implementation could get
    // plausibly wrong while round-tripping its own output perfectly.
    //
    // It stands in for real data: manifests sealed this way are already on Sia, and
    // failing to read them would not be a regression in a feature, it would be a user
    // unable to open their own channels.
    #[test]
    fn decrypts_a_blob_sealed_by_the_web_crypto_implementation() {
        let blob = "AZiISAgkJFOaX+sMlkv3mg5k2qKCX/95ZXPEzXwLpNphBo4rqU1epuXW/URatLgPfI/yLbGQ0Nx0wy24OI6r/2iBUA==";
        let plaintext = decrypt(&vector_key(), blob).expect("decrypts");
        assert_eq!(
            String::from_utf8(plaintext).unwrap(),
            r#"{"version":1,"name":"Test","items":[]}"#
        );
    }

    // The empty payload, whose blob is exactly the minimum: version + nonce + tag.
    #[test]
    fn decrypts_the_empty_payload_vector() {
        let blob = "Abj2IwQ7srFqotlJUolZt1TrcZThtYrqm+6kJIA=";
        assert_eq!(decrypt(&vector_key(), blob).unwrap(), Vec::<u8>::new());
        assert_eq!(B64.decode(blob).unwrap().len(), 1 + NONCE_BYTES + TAG_BYTES);
    }

    #[test]
    fn encrypted_len_is_what_encrypt_returns() {
        let key = [3u8; KEY_BYTES];
        for n in [0usize, 1, 2, 3, 4, 100, 4097] {
            assert_eq!(
                encrypt(&key, &vec![7u8; n]).unwrap().len(),
                encrypted_len(n),
                "{n}"
            );
        }
    }

    #[test]
    fn round_trips_and_uses_a_fresh_nonce_each_time() {
        let key = vector_key();
        let msg = b"the quick brown fox";
        let a = encrypt(&key, msg).unwrap();
        let b = encrypt(&key, msg).unwrap();
        // Reusing a nonce under one key is the way to break GCM, so this is a
        // correctness assertion and not a statistical one.
        assert_ne!(a, b);
        assert_eq!(decrypt(&key, &a).unwrap(), msg);
        assert_eq!(decrypt(&key, &b).unwrap(), msg);
    }

    #[test]
    fn rejects_a_wrong_key_a_tampered_blob_and_a_bad_version() {
        let key = vector_key();
        let blob = encrypt(&key, b"secret").unwrap();

        let mut other = key;
        other[0] ^= 1;
        assert!(decrypt(&other, &blob).is_err());

        // Flip a bit in the ciphertext body; GCM's tag must catch it.
        let mut raw = B64.decode(&blob).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        assert!(decrypt(&key, &B64.encode(&raw)).is_err());

        let mut wrong_version = B64.decode(&blob).unwrap();
        wrong_version[0] = 2;
        let err = decrypt(&key, &B64.encode(&wrong_version)).unwrap_err();
        assert!(err.contains("version"), "{err}");
    }

    // The pad is what makes the settings blob's LENGTH carry no information, so the
    // constant and the resulting size are both part of the format. 174804 is the
    // base64 length the Web Crypto implementation produced for any payload at all.
    #[test]
    fn settings_pad_hides_the_payload_size() {
        let key = vector_key();
        let small = encrypt_settings(&key, br#"{"version":1}"#).unwrap();
        let larger = encrypt_settings(&key, &vec![b'x'; 50_000]).unwrap();

        assert_eq!(SETTINGS_PAD_SIZE, 131_072);
        assert_eq!(small.len(), 174_804);
        assert_eq!(small.len(), larger.len());

        assert_eq!(
            decrypt_settings(&key, &small).unwrap(),
            br#"{"version":1}"#.to_vec()
        );
        assert_eq!(decrypt_settings(&key, &larger).unwrap().len(), 50_000);
    }

    #[test]
    fn settings_overflow_is_an_error_rather_than_a_truncation() {
        let err = encrypt_settings(&vector_key(), &vec![b'x'; SETTINGS_PAD_SIZE]).unwrap_err();
        assert!(err.contains("exceeds"), "{err}");
    }
}

#[cfg(test)]
mod sealed_box_tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn the_public_key_is_standard_x25519() {
        // RFC 7748 section 6.1, Alice. Pins that the published key is the curve's own
        // derivation, so any X25519 implementation can seal to it.
        let seed: [u8; 32] = [
            0x77, 0x07, 0x6d, 0x0a, 0x73, 0x18, 0xa5, 0x7d, 0x3c, 0x16, 0xc1, 0x72, 0x51, 0xb2,
            0x66, 0x45, 0xdf, 0x4c, 0x2f, 0x87, 0xeb, 0xc0, 0x99, 0x2a, 0xb1, 0x77, 0xfb, 0xa5,
            0x1d, 0xb9, 0x2c, 0x2a,
        ];
        assert_eq!(
            hex(&enc_public(&seed)),
            "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"
        );
    }

    #[test]
    fn a_box_opens_for_its_recipient_and_nobody_else() {
        let alice = [1u8; 32];
        let bob = [2u8; 32];
        let sealed = seal_to(&enc_public(&alice), b"hello").unwrap();
        assert_eq!(open_sealed(&alice, &sealed).unwrap(), b"hello");
        assert!(open_sealed(&bob, &sealed).is_err());
    }

    #[test]
    fn two_boxes_of_the_same_bytes_differ() {
        // A fresh ephemeral key per box, so two boxes cannot be matched to one another.
        let alice = enc_public(&[1u8; 32]);
        let a = seal_to(&alice, b"hello").unwrap();
        let b = seal_to(&alice, b"hello").unwrap();
        assert_ne!(a[..32], b[..32]);
        assert_ne!(a, b);
    }

    #[test]
    fn a_tampered_box_does_not_open() {
        let alice = [1u8; 32];
        let sealed = seal_to(&enc_public(&alice), b"hello").unwrap();
        for i in [0, 31, 32, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open_sealed(&alice, &bad).is_err(), "flip at {i}");
        }
        assert!(open_sealed(&alice, &sealed[..20]).is_err());
    }

    #[test]
    fn both_sides_of_a_static_exchange_agree() {
        let alice = [1u8; 32];
        let bob = [2u8; 32];
        assert_eq!(
            enc_shared(&alice, &enc_public(&bob)).unwrap(),
            enc_shared(&bob, &enc_public(&alice)).unwrap()
        );
        assert_ne!(
            enc_shared(&alice, &enc_public(&bob)).unwrap(),
            enc_shared(&alice, &enc_public(&[3u8; 32])).unwrap()
        );
        assert!(enc_shared(&alice, &[0u8; 32]).is_err());
    }

    #[test]
    fn sealed_len_is_what_seal_raw_produces() {
        assert_eq!(
            seal_raw(&[1u8; 32], &[0u8; 32]).unwrap().len(),
            sealed_len(32)
        );
    }

    #[test]
    fn a_low_order_recipient_key_is_refused() {
        // The all-zero key makes every shared secret zero, so a box sealed to it would
        // open for anyone at all.
        assert!(seal_to(&[0u8; 32], b"hello").is_err());
    }
}
