# Media and sparse checkout

These commands help with large media projects. One reads details from media files. The other keeps only part of a project on your disk.

## Commands

| Command | Use it to |
|---|---|
| [media](./media.md) | Read the details of an image, video, audio, PSD, 3D or Adobe file. |
| [sparse-checkout](./sparse-checkout.md) | Keep only some folders or files on disk. |

> **Tip:** For a very large project, combine both ideas when you clone: `takewhale clone --partial --sparse shots,props <url>`. Large files outside those folders are never downloaded. See [clone](./clone.md).
