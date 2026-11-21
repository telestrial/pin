//! A post's files uploaded before the post is made, so a composer can wait on its bytes and
//! the post exists only once they do.
//!
//! The client stages each picked file (`staging`), asks for them to be uploaded under an
//! upload id it chose, and then names them in `publish-post` by that id and their place in
//! it. The attachments themselves never travel back as part of a command: the Curator made
//! them and keeps them here, so nothing a client sends can pass a library item off as one
//! of its own, which a cancel would then delete.
//!
//! Memory only. An upload is either named by a command (and `forget`ed, the pending record
//! carrying it from there), or abandoned, which deletes exactly what it made. What this
//! cannot give back: an upload that finished in a process that then died before either —
//! its objects are pinned and named nowhere. The window is the moment between an upload
//! answering and its post being accepted. A process dying MID-upload leaves only slabs no
//! object names, which `prune_slabs` frees.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Deserialize;

use crate::pending::Publisher;
use crate::staging::Staging;

/// One picked file to upload.
#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct UploadFile {
    #[serde(rename = "stagedID")]
    pub staged_id: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    #[serde(default)]
    pub filename: Option<String>,
}

/// What `upload` is asked.
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UploadRequest {
    #[serde(rename = "uploadID")]
    pub upload_id: String,
    pub files: Vec<UploadFile>,
}

enum Entry {
    /// Still going. `abandoned` once the client has given up on it, so what it makes is
    /// deleted the moment it lands.
    InFlight {
        abandoned: bool,
    },
    Done(Vec<pin_manifest::AttachmentRef>),
}

/// This process's uploads, by upload id.
#[derive(Default)]
pub struct Uploads {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Uploads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Upload the staged files, in one packed upload, and keep what was made under the
    /// request's id. Answers the attachments in the order asked. The staged files are
    /// released either way: the client still holds what was picked. `on_shard` is called
    /// once per shard sent; `pin_sia::packed_upload_shards` over `total_bytes` of what this
    /// answers says how many to expect.
    pub async fn upload<P: Publisher>(
        &self,
        publisher: &P,
        staging: &Staging,
        request: UploadRequest,
        on_shard: Option<pin_sia::ShardCallback>,
    ) -> Result<Vec<pin_manifest::AttachmentRef>, String> {
        let UploadRequest { upload_id, files } = request;
        if !pin_derive::valid_command_id(&upload_id) {
            return Err("an upload id is 1-64 of A-Z a-z 0-9 _ -".into());
        }
        if files.is_empty() {
            return Err("an upload names at least one staged file".into());
        }
        {
            let mut entries = self.entries.lock().unwrap();
            if entries.contains_key(&upload_id) {
                return Err(format!("{upload_id} is already uploading"));
            }
            entries.insert(upload_id.clone(), Entry::InFlight { abandoned: false });
        }
        let result = upload_files(publisher, staging, &files, on_shard).await;
        for file in &files {
            if let Err(e) = staging.remove(&file.staged_id).await {
                log::warn!(
                    "curator upload {upload_id}: release {}: {e}",
                    file.staged_id
                );
            }
        }
        let abandoned = {
            let mut entries = self.entries.lock().unwrap();
            let abandoned = matches!(
                entries.get(&upload_id),
                Some(Entry::InFlight { abandoned: true })
            );
            match (&result, abandoned) {
                (Ok(made), false) => {
                    entries.insert(upload_id.clone(), Entry::Done(made.clone()));
                }
                _ => {
                    entries.remove(&upload_id);
                }
            }
            abandoned
        };
        match result {
            Ok(made) if abandoned => {
                delete_made(publisher, &upload_id, &made).await;
                Err("abandoned".into())
            }
            other => other,
        }
    }

    /// The attachments a finished upload made, while nothing has named or abandoned it.
    pub fn finished(&self, upload_id: &str) -> Option<Vec<pin_manifest::AttachmentRef>> {
        match self.entries.lock().unwrap().get(upload_id) {
            Some(Entry::Done(made)) => Some(made.clone()),
            _ => None,
        }
    }

    /// Hand a finished upload over to whatever now names its objects: nothing here deletes
    /// them after this.
    pub fn forget(&self, upload_id: &str) {
        let mut entries = self.entries.lock().unwrap();
        if matches!(entries.get(upload_id), Some(Entry::Done(_))) {
            entries.remove(upload_id);
        }
    }

    /// Give up on an upload: what it made is deleted, now if it has finished and when it
    /// lands if not. An id nothing holds — never uploaded, already named, already abandoned
    /// — changes nothing.
    pub async fn abandon<P: Publisher>(&self, publisher: &P, upload_id: &str) {
        if let Some(made) = self.give_up(upload_id) {
            delete_made(publisher, upload_id, &made).await;
        }
    }

    /// Mark an upload abandoned: what a finished one made, to delete now, or nothing — an
    /// upload still going deletes its own when it lands.
    pub(crate) fn give_up(&self, upload_id: &str) -> Option<Vec<pin_manifest::AttachmentRef>> {
        let mut entries = self.entries.lock().unwrap();
        match entries.get_mut(upload_id) {
            Some(Entry::InFlight { abandoned }) => {
                *abandoned = true;
                None
            }
            Some(Entry::Done(_)) => match entries.remove(upload_id) {
                Some(Entry::Done(made)) => Some(made),
                _ => unreachable!("matched as done"),
            },
            None => None,
        }
    }
}

async fn upload_files<P: Publisher>(
    publisher: &P,
    staging: &Staging,
    files: &[UploadFile],
    on_shard: Option<pin_sia::ShardCallback>,
) -> Result<Vec<pin_manifest::AttachmentRef>, String> {
    let mut readers = Vec::with_capacity(files.len());
    for file in files {
        readers.push(staging.reader(&file.staged_id).await?);
    }
    let uploaded = publisher.upload(readers, on_shard).await?;
    if uploaded.len() != files.len() {
        return Err(format!(
            "the upload answered {} objects for {} files",
            uploaded.len(),
            files.len()
        ));
    }
    Ok(files
        .iter()
        .zip(uploaded)
        .map(|(file, u)| pin_manifest::AttachmentRef {
            url: u.item_url,
            mime_type: file.mime_type.clone(),
            filename: file.filename.clone(),
            byte_size: u.byte_size,
            content_hash: Some(u.content_hash),
            object_id: Some(u.id),
        })
        .collect())
}

async fn delete_made<P: Publisher>(
    publisher: &P,
    upload_id: &str,
    made: &[pin_manifest::AttachmentRef],
) {
    let ids: Vec<String> = made.iter().filter_map(|a| a.object_id.clone()).collect();
    let failed = publisher.delete_objects(ids).await;
    if !failed.is_empty() {
        // Nothing records them past this; the same loss as a process dying here.
        log::warn!(
            "curator upload {upload_id}: {} abandoned object(s) not deleted",
            failed.len()
        );
    }
}
