// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Compression error types

use takewhale_security::encryption::EncryptionError;
use thiserror::Error;

/// Result type alias for compression operations
pub type CompressionResult<T> = Result<T, CompressionError>;

/// Errors that can occur during compression operations
#[derive(Error, Debug)]
pub enum CompressionError {
    /// Compression operation failed
    #[error("compression failed: {0}")]
    CompressionFailed(String),

    /// Decompression operation failed
    #[error("decompression failed: {0}")]
    DecompressionFailed(String),

    /// Invalid input data
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Unsupported compression algorithm
    #[error("unsupported algorithm: {0}")]
    UnsupportedAlgorithm(String),

    /// I/O error occurred
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Zstd-specific error
    #[error("zstd error: {0}")]
    ZstdError(String),

    /// Brotli-specific error
    #[error("brotli error: {0}")]
    BrotliError(String),

    /// Decompressed output would exceed the caller's limit (#114). Never
    /// answered with the raw-bytes fallback: the bytes cannot be a valid
    /// object of the allowed size.
    #[error("decompressed output is over the {0}-byte limit")]
    OutputTooLarge(usize),

    /// A sealed (MGEN) object did not open with the configured key: a byte
    /// was changed or the envelope was cut short. The key itself was checked
    /// against the repository before use, so this is damage, not a wrong key,
    /// and readers may treat it like a failed hash check (the message says
    /// "integrity check", which is what `fsck` looks for). A missing key is
    /// not this: it stays [`CompressionError::DecompressionFailed`].
    #[error("sealed object failed integrity check: {0}")]
    SealBroken(String),

    /// Generic error for opaque error types
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl CompressionError {
    /// Create a compression failed error
    pub fn compression_failed<S: Into<String>>(msg: S) -> Self {
        CompressionError::CompressionFailed(msg.into())
    }

    /// Create a decompression failed error
    pub fn decompression_failed<S: Into<String>>(msg: S) -> Self {
        CompressionError::DecompressionFailed(msg.into())
    }

    /// Create an invalid input error
    pub fn invalid_input<S: Into<String>>(msg: S) -> Self {
        CompressionError::InvalidInput(msg.into())
    }

    /// Create an unsupported algorithm error
    pub fn unsupported_algorithm<S: Into<String>>(algorithm: S) -> Self {
        CompressionError::UnsupportedAlgorithm(algorithm.into())
    }

    /// Create a zstd-specific error
    pub fn zstd_error<S: Into<String>>(msg: S) -> Self {
        CompressionError::ZstdError(msg.into())
    }

    /// Create a brotli-specific error
    pub fn brotli_error<S: Into<String>>(msg: S) -> Self {
        CompressionError::BrotliError(msg.into())
    }

    /// Check if this is a compression failed error
    pub fn is_compression_failed(&self) -> bool {
        matches!(self, CompressionError::CompressionFailed(_))
    }

    /// Check if this is a decompression failed error
    pub fn is_decompression_failed(&self) -> bool {
        matches!(self, CompressionError::DecompressionFailed(_))
    }

    /// Check if this is an I/O error
    pub fn is_io(&self) -> bool {
        matches!(self, CompressionError::Io(_))
    }
}

impl CompressionError {
    /// Why an envelope did not open. A failed tag or a cut-short envelope
    /// means the bytes or the key are wrong; anything else is a failed
    /// decompression.
    pub(crate) fn from_open(context: &str, e: &EncryptionError) -> Self {
        match e {
            EncryptionError::DecryptionFailed(_) | EncryptionError::InvalidCiphertext(_) => {
                Self::SealBroken(format!("{context}: {e}"))
            }
            _ => Self::decompression_failed(format!("{context}: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compression_error_creation() {
        let err = CompressionError::compression_failed("test compression");
        assert!(err.is_compression_failed());
        assert_eq!(err.to_string(), "compression failed: test compression");
    }

    #[test]
    fn test_decompression_error_creation() {
        let err = CompressionError::decompression_failed("test decompression");
        assert!(err.is_decompression_failed());
        assert_eq!(err.to_string(), "decompression failed: test decompression");
    }

    #[test]
    fn test_invalid_input_error() {
        let err = CompressionError::invalid_input("empty data");
        assert_eq!(err.to_string(), "invalid input: empty data");
    }

    #[test]
    fn test_unsupported_algorithm_error() {
        let err = CompressionError::unsupported_algorithm("gzip");
        assert_eq!(err.to_string(), "unsupported algorithm: gzip");
    }

    #[test]
    fn test_io_error_conversion() {
        let io_err = std::io::Error::other("read failed");
        let comp_err = CompressionError::from(io_err);
        assert!(comp_err.is_io());
    }
}
