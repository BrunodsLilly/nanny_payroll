//! [`ObjectStore`] on S3: `(space, id)` is the object `<space>/<id>` in one private bucket.
//! The bucket's versioning keeps earlier envelopes for a while (a lifecycle rule in `infra/`).

use aws_sdk_s3::Client;
use aws_sdk_s3::primitives::ByteStream;
use nanny_api_server::{Bytes, valid_id};
use nanny_api_server::{ObjectStore, Space, StoreError};

#[derive(Clone, Debug)]
pub struct S3Objects {
    client: Client,
    bucket: String,
}

impl S3Objects {
    pub fn new(client: Client, bucket: impl Into<String>) -> Self {
        S3Objects {
            client,
            bucket: bucket.into(),
        }
    }
}

/// The S3 key of an object.
pub fn object_key(space: Space, id: &str) -> String {
    format!("{}/{id}", space.as_str())
}

/// The id in an S3 key of `space`, if the key is one of ours.
pub fn id_of_key(space: Space, key: &str) -> Option<&str> {
    let id = key.strip_prefix(space.as_str())?.strip_prefix('/')?;
    valid_id(id).then_some(id)
}

fn failed(what: &str, e: impl std::error::Error) -> StoreError {
    // The SDK's display is terse; the source chain has the reason.
    let mut msg = format!("{what}: {e}");
    let mut src = e.source();
    while let Some(s) = src {
        msg.push_str(&format!(": {s}"));
        src = s.source();
    }
    StoreError(msg)
}

impl ObjectStore for S3Objects {
    async fn put(&self, space: Space, id: &str, body: Bytes) -> Result<(), StoreError> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(object_key(space, id))
            .content_type("application/octet-stream")
            .body(ByteStream::from(body.to_vec()))
            .send()
            .await
            .map_err(|e| failed("put", e))?;
        Ok(())
    }

    async fn get(&self, space: Space, id: &str) -> Result<Option<Bytes>, StoreError> {
        let res = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(object_key(space, id))
            .send()
            .await;
        match res {
            Ok(out) => {
                let data = out.body.collect().await.map_err(|e| failed("read", e))?;
                Ok(Some(Bytes::from(data.into_bytes().to_vec())))
            }
            Err(e) if e.as_service_error().is_some_and(|s| s.is_no_such_key()) => Ok(None),
            Err(e) => Err(failed("get", e)),
        }
    }

    async fn delete(&self, space: Space, id: &str) -> Result<(), StoreError> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(object_key(space, id))
            .send()
            .await
            .map_err(|e| failed("delete", e))?;
        Ok(())
    }

    async fn list(
        &self,
        space: Space,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, StoreError> {
        let prefix = format!("{}/", space.as_str());
        let mut req = self
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(&prefix)
            .max_keys(limit.min(1000) as i32);
        if let Some(a) = after {
            req = req.start_after(object_key(space, a));
        }
        let out = req.send().await.map_err(|e| failed("list", e))?;
        Ok(out
            .contents()
            .iter()
            .filter_map(|o| o.key())
            .filter_map(|k| id_of_key(space, k))
            .map(str::to_string)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn keys_round_trip_and_stay_in_their_space() {
        assert_eq!(object_key(Space::Owner, ID), format!("owner/{ID}"));
        assert_eq!(object_key(Space::Nanny, ID), format!("nanny/{ID}"));
        assert_eq!(id_of_key(Space::Nanny, &format!("nanny/{ID}")), Some(ID));
        assert_eq!(id_of_key(Space::Nanny, &format!("owner/{ID}")), None);
        assert_eq!(id_of_key(Space::Nanny, &format!("nannyx/{ID}")), None);
        assert_eq!(id_of_key(Space::Nanny, "nanny/notes.txt"), None);
    }
}
