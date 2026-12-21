# Summary

[Introduction](./introduction.md)

# Getting Started

- [Install Takewhale](./installation/README.md)
  - [Linux x64](./installation/linux-x64.md)
  - [Linux ARM64](./installation/linux-arm64.md)
  - [macOS Intel](./installation/macos-intel.md)
  - [macOS Apple Silicon](./installation/macos-arm64.md)
  - [Windows x64](./installation/windows-x64.md)
  - [Windows ARM64](./installation/windows-arm64.md)
  - [Build from Source](./installation/from-source.md)
- [Quickstart](./quickstart.md)
- [Settings](./configuration.md)

# User Guides

- [Basic Workflow](./guides/basic-workflow.md)
- [Desktop App](./guides/desktop-app.md)
- [Branching Strategies](./guides/branching-strategies.md)
- [Merging Media Files](./guides/merging-media.md)
- [Working with Remote Repositories](./guides/remote-repos.md)
- [Storage Backend Configuration](./guides/storage-config.md)
- [Delta Compression Guide](./guides/delta-compression.md)
- [Performance Optimization](./guides/performance.md)
- [Troubleshooting](./guides/troubleshooting.md)

# CLI Reference

- [CLI overview](./cli/README.md)
- [Core commands](./cli/core-commands.md)
  - [takewhale init](./cli/init.md)
  - [takewhale config](./cli/config.md)
  - [takewhale add](./cli/add.md)
  - [takewhale commit](./cli/commit.md)
  - [takewhale status](./cli/status.md)
  - [takewhale ls-files](./cli/ls-files.md)
  - [takewhale log](./cli/log.md)
  - [takewhale diff](./cli/diff.md)
  - [takewhale show](./cli/show.md)
- [Branch management](./cli/branch-management.md)
  - [takewhale branch](./cli/branch.md)
  - [takewhale merge](./cli/merge.md)
  - [takewhale rebase](./cli/rebase.md)
  - [takewhale cherry-pick](./cli/cherry-pick.md)
  - [takewhale bisect](./cli/bisect.md)
  - [takewhale stash](./cli/stash.md)
  - [takewhale reset](./cli/reset.md)
  - [takewhale restore](./cli/restore.md)
  - [takewhale revert](./cli/revert.md)
  - [takewhale tag](./cli/tag.md)
  - [takewhale lock](./cli/lock.md)
- [Remote operations](./cli/remote-operations.md)
  - [takewhale clone](./cli/clone.md)
  - [takewhale remote](./cli/remote.md)
  - [takewhale fetch](./cli/fetch.md)
  - [takewhale push](./cli/push.md)
  - [takewhale pull](./cli/pull.md)
  - [takewhale download](./cli/download.md)
  - [takewhale auth](./cli/auth.md)
- [Media and sparse checkout](./cli/media-sparse.md)
  - [takewhale media](./cli/media.md)
  - [takewhale sparse-checkout](./cli/sparse-checkout.md)
- [Maintenance commands](./cli/maintenance.md)
  - [takewhale gc](./cli/gc.md)
  - [takewhale fsck](./cli/fsck.md)
  - [takewhale verify](./cli/verify.md)
  - [takewhale stats](./cli/stats.md)
  - [takewhale reflog](./cli/reflog.md)
  - [takewhale key](./cli/key.md)

# Advanced Topics

- [Custom Merge Strategies](./advanced/custom-merge.md)
- [Backup and Recovery](./advanced/backup-recovery.md)
- [Moving Files into Takewhale](./advanced/migration.md)
- [CI/CD Integration](./advanced/cicd.md)
- [Large Files](./advanced/large-files.md)

# Architecture

- [Architecture Overview](./architecture/README.md)
- [Core Concepts](./architecture/concepts.md)
  - [Object Database (ODB)](./architecture/odb.md)
  - [Content-Addressable Storage](./architecture/cas.md)
  - [BLAKE3 Hashing](./architecture/blake3.md)
  - [Delta Encoding](./architecture/delta-encoding.md)
  - [Compression Strategy](./architecture/compression.md)
- [Storage Backends](./architecture/storage-backends.md)
  - [Cloud Packs](./architecture/cloud-packs.md)
  - [Local Folder Backend](./architecture/backend-local.md)
  - [Amazon S3 Backend](./architecture/backend-s3.md)
  - [Azure Blob Storage Backend](./architecture/backend-azure.md)
  - [Backblaze B2 Backend (untested)](./architecture/backend-b2.md)
  - [Google Cloud Storage Backend](./architecture/backend-gcs.md)
  - [MinIO Backend](./architecture/backend-minio.md)
  - [DigitalOcean Spaces Backend (untested)](./architecture/backend-do.md)
- [Media-Aware Merging](./architecture/media-merging.md)
- [Branch Model](./architecture/branching.md)
- [Security](./architecture/security.md)

# Reference

- [Configuration Reference](./reference/config.md)
- [Authentication](./reference/authentication.md)
- [Environment Variables](./reference/environment.md)
- [File Formats](./reference/file-formats.md)
- [Server API](./reference/api.md)
- [Takewhale and Git LFS](./reference/vs-git-lfs.md)
- [Frequently Asked Questions](./reference/faq.md)

# Contributing

- [How to Contribute](./contributing/README.md)
- [Development Setup](./contributing/development.md)
- [Code of Conduct](./contributing/code-of-conduct.md)
- [Making a Release](./contributing/releases.md)
