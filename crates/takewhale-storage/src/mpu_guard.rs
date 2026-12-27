// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Aborts an S3 multipart upload that was not stored, including when the
//! future running it is dropped (client disconnect, outer timeout). Parts left
//! behind stay in the bucket and are billed.

use anyhow::Result;
use aws_sdk_s3::Client;
use tokio::task::JoinSet;
use tracing::warn;

/// Part uploads in flight, each returning `(part number, ETag)`.
pub(crate) type Parts = JoinSet<Result<(i32, String)>>;

pub(crate) struct MpuGuard {
    pub(crate) parts: Parts,
    client: Client,
    bucket: String,
    key: String,
    upload_id: String,
    armed: bool,
}

impl MpuGuard {
    pub(crate) fn new(client: Client, bucket: String, key: String, upload_id: String) -> Self {
        Self {
            parts: JoinSet::new(),
            client,
            bucket,
            key,
            upload_id,
            armed: true,
        }
    }

    /// The object is stored; there is nothing to abort.
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }

    /// Abort now. Stays armed until the abort has returned, so a drop part way
    /// through still cleans up.
    pub(crate) async fn abort(&mut self) {
        abort(
            &mut self.parts,
            &self.client,
            &self.bucket,
            &self.key,
            &self.upload_id,
        )
        .await;
        self.armed = false;
    }
}

impl Drop for MpuGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // Not `tokio::spawn`: that panics outside a runtime.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            warn!(key = %self.key, "no runtime: unused multipart parts were not aborted");
            return;
        };
        // A drop while CompleteMultipartUpload is in flight also lands here.
        // That is harmless: an abort never removes a completed object, it only
        // answers NoSuchUpload.
        let mut parts = std::mem::take(&mut self.parts);
        let client = self.client.clone();
        let (bucket, key, upload_id) = (
            self.bucket.clone(),
            self.key.clone(),
            self.upload_id.clone(),
        );
        runtime.spawn(async move {
            abort(&mut parts, &client, &bucket, &key, &upload_id).await;
        });
    }
}

async fn abort(parts: &mut Parts, client: &Client, bucket: &str, key: &str, upload_id: &str) {
    parts.abort_all();
    // Let the aborted part requests stop first, so nothing more is sent after
    // the abort. The store may still finish a part it has already received.
    while parts.join_next().await.is_some() {}
    if let Err(error) = client
        .abort_multipart_upload()
        .bucket(bucket)
        .key(key)
        .upload_id(upload_id)
        .send()
        .await
    {
        warn!(key = %key, error = %error, "abort of unused multipart parts failed");
    }
}
