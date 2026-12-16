use super::*;
use std::collections::{BTreeMap, btree_map::Entry};
use std::path::Path;

/// Keep ordered occurrences separate from publication. Only one image is ever
/// being decoded; the other entries hold metadata and private file guards.
pub(super) struct Batch {
    digests: Vec<String>,
    unique: BTreeMap<String, BatchObject>,
    pub(super) may_shift_color: bool,
}

struct BatchObject {
    object: Object,
    staged: Option<Staged>,
}

impl BatchObject {
    fn prepare(db: &Connection, root: &Path, image: &PreparedImage) -> Result<Self> {
        let mime = match image.mime {
            ImageMime::Jpeg => "image/jpeg",
            ImageMime::Png => "image/png",
        };
        if let Some(existing) = object(db, &image.digest)?
            && existing.width == image.width
            && existing.height == image.height
            && existing.mime == mime
            && existing.read(root, &image.digest).is_ok()
        {
            return Ok(Self {
                object: existing,
                staged: None,
            });
        }
        let generation = id();
        let staged = Staged::prepare(root, &generation, &image.bytes)?;
        Ok(Self {
            object: Object {
                generation,
                mime: mime.into(),
                size: image.bytes.len() as u32,
                width: image.width,
                height: image.height,
            },
            staged: Some(staged),
        })
    }
}

impl Batch {
    pub(super) fn prepare(db: &Connection, root: &Path, inputs: Vec<impl Read>) -> Result<Self> {
        let mut batch = Self {
            digests: Vec::with_capacity(inputs.len()),
            unique: BTreeMap::new(),
            may_shift_color: false,
        };
        for reader in inputs {
            let bytes = read_full(reader, MAX_INPUT).map_err(|e| {
                if e.kind() == std::io::ErrorKind::FileTooLarge {
                    classify(ImageError::InputTooLarge)
                } else {
                    AppError::new("ATTACHMENT_READ_FAILED", "无法读取所选图片")
                }
            })?;
            let image = prepare_image(&bytes, MAX_OUTPUT, DECODER_BUDGET).map_err(classify)?;
            drop(bytes);
            if let Entry::Vacant(entry) = batch.unique.entry(image.digest.clone()) {
                entry.insert(BatchObject::prepare(db, root, &image)?);
            }
            batch.digests.push(image.digest);
            batch.may_shift_color |= image.may_shift_color;
        }
        Ok(batch)
    }

    pub(super) fn fingerprint(&self, edit: &Insertion) -> Result<String> {
        // Retries of a single insertion must still match pre-batch receipts.
        let (tag, identity) = if self.digests.len() == 1 {
            ("local-image-v1", json!(self.digests[0]))
        } else {
            ("local-images-v1", json!(self.digests))
        };
        let bytes = serde_json::to_vec(&json!([
            tag,
            edit.note,
            edit.source,
            edit.start,
            edit.end,
            identity
        ]))?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }

    pub(super) fn response(&self, note: Value, may_shift_color: bool) -> Value {
        json!({"note":note,"digest":self.digests[0],"digests":self.digests,"may_shift_color":may_shift_color})
    }

    pub(super) fn publish(&self, tx: &Connection, account: bool) -> Result<()> {
        for (digest, image) in &self.unique {
            if image.staged.is_some() {
                image.object.publish(tx, digest)?;
            }
        }
        if account {
            // Budget against the new note, including any old uploads that its
            // references reactivated. The caller rolls back all changes on error.
            let sizes = self
                .unique
                .iter()
                .map(|(digest, image)| (digest.clone(), image.object.size));
            if !can_queue_uploads(tx, sizes)? {
                return Err(AppError::new(
                    "ATTACHMENT_PENDING_LIMIT",
                    "待上传图片已达本机上限",
                ));
            }
            for digest in self.unique.keys() {
                enqueue_upload(tx, digest)?;
            }
        }
        Ok(())
    }

    pub(super) fn keep_on_commit_attempt(&mut self) {
        for image in self.unique.values_mut() {
            if let Some(stage) = image.staged.as_mut() {
                stage.keep_on_commit_attempt();
            }
        }
    }
}

impl Insertion {
    pub(super) fn with_images(&self, batch: &Batch) -> Result<String> {
        let mut value = self.source[..self.start].to_owned();
        let mut expected = Vec::with_capacity(batch.digests.len());
        for digest in &batch.digests {
            if !value.is_empty() && !value.ends_with("\n\n") {
                value.push_str(if value.ends_with('\n') { "\n" } else { "\n\n" });
            }
            let image = &batch.unique[digest].object;
            let start = value.len();
            value.push_str(&format!(
                "![]({PREFIX}{digest}?h={}&w={})",
                image.height, image.width
            ));
            expected.push((start..value.len(), digest));
        }
        let after = &self.source[self.end..];
        if !after.is_empty() && !after.starts_with("\n\n") {
            value.push_str(if after.starts_with('\n') {
                "\n"
            } else {
                "\n\n"
            });
        }
        value.push_str(after);
        let value = content(value)?;
        let refs = image_references(&value).map_err(|_| {
            AppError::new("ATTACHMENT_REFERENCE_LIMIT", "图片引用过多或正文过于复杂")
        })?;
        if refs.len() > MAX_NODES {
            return Err(AppError::new(
                "ATTACHMENT_REFERENCE_LIMIT",
                "每篇笔记最多可插入 100 处图片",
            ));
        }
        if !expected.iter().all(|(range, digest)| {
            refs.iter()
                .any(|r| r.source == *range && &r.digest == *digest)
        }) {
            return Err(AppError::new(
                "ATTACHMENT_INVALID_POSITION",
                "当前位置不能插入图片，请选择普通正文",
            ));
        }
        Ok(value)
    }
}
