[Русский](README.md) · **English**

<p align="center">
  <img src="Design/Icons/Hint-Series/52-Pulse-Straight/AppIcon.png" alt="" width="104" height="104">
</p>

<h1 align="center">DickTator</h1>

<p align="center">Offline dictation in Russian and English</p>

<p align="center">
  <strong><a href="https://github.com/elaylama/DickTator/releases/latest/download/DickTator.dmg">Download DickTator.dmg</a></strong> ·
  <a href="https://github.com/elaylama/DickTator/releases/latest/download/DickTator.dmg.sha256">SHA-256</a> ·
  <a href="https://github.com/elaylama/DickTator/releases/latest">Release notes</a>
</p>

<p align="center">
  GitVerse · <a href="https://gitverse.ru/elay/DickTator/releases/download/v0.4/DickTator.dmg">Download DMG 0.4</a> ·
  <a href="https://gitverse.ru/elay/DickTator/releases/download/v0.4/SHA256SUMS.txt">SHA-256</a> ·
  <a href="https://gitverse.ru/elay/DickTator/releases">All versions</a>
</p>

<p align="center">Version 0.4 · macOS 14+ · Apple silicon (M1 or later)</p>

[Source on GitVerse](https://gitverse.ru/elay/DickTator) · [GitHub](https://github.com/elaylama/DickTator) · [Pull requests](https://github.com/elaylama/DickTator/pulls)

GitVerse mirrors branches, tags and [Mac releases](https://gitverse.ru/elay/DickTator/releases) from GitHub every hour. The in-app update check still uses GitHub.

## Windows x64

The [Rust preview for Windows 10 and 11](Windows/README.txt) includes both models, has a Russian interface and runs offline. Updates are manual. [Build the ZIP from source](CONTRIBUTING.md#windows-x64).

1. Extract `DickTator-windows-x64.zip` and run **DickTator.exe**. Wait for **Можно диктовать** (Ready).
2. Choose **Английский** for English. Click the test field, hold **F8**, wait for **Слушаю** (Listening) and speak. Release F8 to insert the text. **Esc** cancels.
3. Choose a microphone, click **В трей** (Minimize to tray) and try a blank document. Click the tray icon to reopen settings.

If you see **Текст готов** (Text ready), click **Скопировать** (Copy) within 30 seconds. For **Проверь вставку** (Check insertion), look in the editor first to avoid a duplicate. Only manual copying replaces clipboard contents.

[Build and verify the Windows ZIP](CONTRIBUTING.md#windows-x64) · [Windows checks](TESTING.md#windows-x64)

## macOS

In **0.4**, choose **Проверить диктовку…** (Test dictation) from the microphone menu. Switch between RU and EN, choose a shortcut and microphone, and try dictation in the same window. Locking your Mac clears the test field.

Automatic insertion is on by default. Click in a text field, hold **right ⌥ Option** and speak. A live preview appears as you talk. Release the key to insert the text at your cursor. Press **Esc** while holding the key to cancel.

To review the result first, turn off **Вставлять автоматически** (Insert automatically). In this mode DickTator skips inspection of the focused field. Click **Скопировать** (Copy) on the banner within 30 seconds, then paste the text where you want it.

![DickTator setup and live dictation in light and dark mode](Design/Interface.png)

## Why DickTator

- **Fast feedback.** On an M4 Pro, the first draft was ready in about **0.56 seconds** in both languages. That’s the median in a [recognition benchmark](TESTING.md#распознавание) with 51 Russian and 10 English synthetic phrases. The figure excludes microphone startup and text insertion.
- **Works offline.** The app includes everything it needs for dictation. No account, subscription or internet connection required.
- **Private by design.** Speech is processed in memory on your Mac. DickTator saves no audio files or dictation history.
- **You decide when to send.** Replace selected text in a document or draft a chat reply. DickTator never presses Enter for you.
- **Fits your setup.** Choose the shortcut, microphone, dictation language and launch-at-login option from the menu bar. The interface is in Russian. You select the dictation language manually.

Already using DickTator? [How to update](#updates).

## Installation

1. Download `DickTator.dmg` and the matching SHA-256 file from the same release on [GitHub](https://github.com/elaylama/DickTator/releases/latest) or [GitVerse](https://gitverse.ru/elay/DickTator/releases). With both files in Downloads, run the command for your download site in Terminal. Continue only if you see `DickTator.dmg: OK`.
2. Open the disk image and drag **DickTator** to **Applications**. Eject the image and launch DickTator from Applications. Look for the microphone in the menu bar at the top of the screen.
3. Click **Разрешить** (Allow) next to the microphone and confirm the macOS prompt. Click **Настроить** (Set up) next to Accessibility. This permission enables the global shortcut and text insertion. [Choose which apps to allow](#permissions).
4. Russian is the default. To dictate in English, select **EN** in the test window or open the microphone menu and choose **Язык → Английский** (Language → English). Choose **Русский** to switch back.
5. Click the test field, hold **right ⌥ Option**, say “Hello, how are you?” and release. Click **Готово** (Done) once the app has both permissions and finishes loading.

**GitHub**

```sh
cd ~/Downloads && shasum -a 256 -c DickTator.dmg.sha256
```

**GitVerse**

```sh
cd ~/Downloads && shasum -a 256 -c SHA256SUMS.txt
```

> **First launch.** Version 0.4 has an ad hoc signature and has not been signed with Developer ID or notarized by Apple. If macOS cannot verify the developer, compare the checksum with the [release](https://github.com/elaylama/DickTator/releases/latest). If you trust the source, go to **System Settings → Privacy & Security** after the first launch attempt and select **Open Anyway** for DickTator. Stop if macOS reports malware. [Apple’s guide](https://support.apple.com/en-us/102445).

### Permissions

Go to **System Settings → Privacy & Security → Accessibility** and enable **DickTator**. If it’s missing, click **+** and select DickTator in Applications.

If macOS 27.3 or later shows **System & App Protection Override**, open the settings for **DickTator**. Click **+** inside its panel to add just the apps you want to dictate into. Start with TextEdit, for example, and choose **Ask First** or **At Any Time**. [Apple explains what these permissions allow](https://support.apple.com/en-us/149699). The global shortcut has yet to be verified with app-specific access. Dictation does not require Full Disk Access or Screen Recording.

## If text doesn’t appear

- **Не слышу речи** (No speech detected) — check the microphone and try again. If you see **Микрофон отключён** (Microphone disconnected), reconnect it or choose another input.
- **Текст готов** (Text ready) — click **Скопировать** (Copy) within 30 seconds and paste manually.
- **Проверь вставку** (Check insertion) — check the field first. DickTator avoids retrying automatically so you don’t get duplicate text.
- If the shortcut doesn’t respond, check permissions, microphone selection and conflicting shortcuts. Click the menu bar microphone and choose **Проверить диктовку…** (Test dictation).

In some editors DickTator briefly uses the system clipboard to paste. Third-party clipboard managers may retain that text. Check names, amounts and dates before sending.

## Updates

**Using 0.2?** [Download the current DMG](https://github.com/elaylama/DickTator/releases/latest/download/DickTator.dmg) once, quit DickTator and [install](#installation) it over the old copy. Version 0.2 has no built-in update checker.

**Starting with 0.3**, use the menu bar microphone.

1. Choose **Проверить обновления…** (Check for updates). DickTator checks for a newer stable GitHub release.
2. Click **Скачать DMG** (Download DMG). The file appears in Downloads once its size and SHA-256 have been verified. You can cancel the transfer.
3. Click **Открыть DMG и выйти** (Open DMG and quit). In Finder, drag DickTator into Applications, confirm replacement and relaunch. macOS may ask for permissions again.

Checks run only when requested. GitHub receives a standard network request, including your IP address. DickTator sends no audio, text or preferences. Dictation works offline. If GitHub is unavailable, download the update manually from [GitVerse](https://gitverse.ru/elay/DickTator/releases).

**Uninstalling.** Quit, revoke permissions and move the app from Applications to the Trash.

## Source and license

I built DickTator using [Telegram Messenger’s TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) and the Rust library from the [original dkaraush/tinyasr repository](https://github.com/dkaraush/tinyasr). DickTator is an independent project for macOS and Windows.

DickTator and TinyASR are available under the [Apache License 2.0](LICENSE). Voice activity detection uses [Silero VAD](https://github.com/snakers4/silero-vad) under the [MIT License](Resources/Licenses/Silero-MIT.txt). [Component versions and credits](Resources/Licenses/NOTICE.txt).

Building on Mac requires Xcode and Rust. Run `./Build.command` in the project root. Changes to `main` go through pull requests.

[Build and contribute](CONTRIBUTING.md) · [Architecture](ARCHITECTURE.md) · [Test results](TESTING.md) · [Roadmap](ROADMAP.md)
