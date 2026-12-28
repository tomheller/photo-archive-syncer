# Changelog

## v0.2.0-beta.3 (2026-12-28)

### Changes

- **Licenses:** Settings lists the licenses of everything the app contains
- Add the MIT license

## v0.2.0-beta.2 (2026-12-28)

### Changes

- **Setup guide:** a step to download the model for tags and content search

## v0.2.0-beta.1 (2026-12-28)

A first test of the packaged app for Linux and macOS. See v0.2.0 below for what the app does.

- The AppImage, the `.deb` and the macOS app have not been tried yet. Keep your own copy of your photos.
- The apps are not signed with an Apple certificate, so macOS warns at the first start.

## v0.2.0 (not released yet)

The first release: a photo and video archive that lives on your own computer.

### What it does

- **Import** from any folder, from Android phones over USB (WhatsApp media, camera, SD card) and from Google Takeout. Files are copied into your own library, never moved.
- **Duplicates:** exact copies are merged on import; look-alikes are shown side by side for you to decide.
- **WhatsApp chats:** photos are matched to the chat and sender, using your own encrypted backup and key. The key is kept in the system keychain or in 1Password.
- **Find things:** by date, place, trip, person, chat, tag and album. Faces and tags are worked out on your computer.
- **Backups:** a daily copy of the database, and a way back from it, or from the files alone.
- **Search by content (optional):** download a small image model from the setup guide or Settings, and search for things like "beach" or "birthday cake". It runs on your computer.
- **Setup guide** with test buttons for the phone, the WhatsApp backup and the key.
- **Updates:** the app looks for new versions and installs them when you say so. Before a new version changes the database, a copy is kept.

### Before you install

- The app is developed on Linux. The packaged macOS app has not been tried yet.
- It is not signed with an Apple certificate, so macOS warns at the first start.
- `adb` is needed for phones, and `ffmpeg` for some videos.
