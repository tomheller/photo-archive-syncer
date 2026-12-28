# Photo Archive Syncer

A photo and video archive that lives on your own computer. It collects pictures from folders,
Android phones, WhatsApp and Google Takeout into one library, without duplicates.

## Install

Download the file for your system from the
[latest release](https://github.com/tomheller/photo-archive-syncer/releases/latest):

| System | File |
|---|---|
| Linux | `.AppImage`, or `.deb` for Debian and Ubuntu |
| macOS, Apple silicon | `aarch64.dmg` |
| macOS, Intel | `x64.dmg` |

On Linux, make the AppImage executable first. The app is not signed with an Apple certificate, so
macOS warns at the first start: try to open it once, then choose *Open Anyway* under
System Settings > Privacy & Security.

The app uses these tools when they are installed: `adb` (phones), `ffmpeg` (some videos),
`op` (a WhatsApp key kept in 1Password) and `rclone` (Takeout files from Google Drive).
Settings shows which ones it found.

## Optional: search by what is in a picture

Finding faces works out of the box. Tags ("beach", "dog") and searching by content need an image model, a
one-time download of about 155 MB: open **Settings > Tags and content search**, or the last step of the
setup guide, choose **Download model**, then **Start tagging**. The model runs on your computer and no photo is uploaded.

## Updates

It looks for new versions and offers to install them. You can switch that off in Settings.

## Build it yourself

You need Node.js, a Rust toolchain and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev
```

On Linux, `npm run install:local` builds the release app and adds it to your launcher. It shares
its library with `tauri dev`, so do not run both at once.

`scripts/gate.sh` runs every check that CI runs. `scripts/release.sh X.Y.Z` cuts a release; read the
[release checklist](docs/release-checklist.md) first.

## License

MIT, see [LICENSE](LICENSE).

The two face models in `src-tauri/models` come from [OpenCV Zoo](https://github.com/opencv/opencv_zoo) and keep their
own licenses: [YuNet](https://github.com/opencv/opencv_zoo/blob/main/models/face_detection_yunet/LICENSE) is MIT
(Copyright (c) 2020 Shiqi Yu), [SFace](https://github.com/opencv/opencv_zoo/blob/main/models/face_recognition_sface/LICENSE)
is Apache 2.0.
