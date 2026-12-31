# Разработка · Contributing

**Русский** · [English](#english)

## Windows x64

Для сборки на Windows x64 установи PowerShell 7, Rust через rustup и Visual Studio Build Tools с компонентами «Разработка классических приложений на C++» и Windows SDK. Команды ниже выполняются в PowerShell из корня проекта. Для первой сборки нужен интернет. Версии библиотек зафиксированы в [Cargo.lock](Windows/Cargo.lock), ревизия и SHA-256 моделей в [Models.lock](Resources/Models.lock).

On Windows x64, install PowerShell 7, rustup and Visual Studio Build Tools with Desktop development with C++ and a Windows SDK. Run these commands at the repository root. Only the initial dependency and model downloads require internet access.

```powershell
$env:RUSTUP_TOOLCHAIN = "1.101.0-x86_64-pc-windows-msvc"
rustup toolchain install $env:RUSTUP_TOOLCHAIN --profile minimal --component rustfmt,clippy
./Windows/Build.ps1
cargo fmt --manifest-path Windows/Cargo.toml --check
cargo clippy --manifest-path Windows/Cargo.toml --release --locked --all-targets --no-deps -- -D warnings
```

`./Windows/Build.ps1 -PrepareOnly` только загружает и проверяет модели. Полная сборка запускает тесты, проверяет обе модели на тишине и кладёт ZIP с контрольной суммой в `.build/windows`. Для скачанного архива укажи путь к нему в `$zip` и положи файл `.sha256` рядом.

Use `-PrepareOnly` to prepare the models. The full build runs release tests, checks both languages on silence and produces the ZIP and checksum. To verify a download, point `$zip` at the archive and keep the checksum file alongside it.

```powershell
$zip = ".build/windows/DickTator-windows-x64.zip"
$expected = (Get-Content "$zip.sha256").Split(" ")[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw "ZIP checksum mismatch" }
$dir = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
Expand-Archive $zip -DestinationPath $dir
$test = Start-Process "$dir/DickTator.exe" -ArgumentList "--self-test" -Wait -PassThru
if ($test.ExitCode -ne 0) { throw "Self-test failed" }
```

[Проверки Windows](TESTING.md#windows-x64) · [Windows quick start](Windows/README.txt)

## Сборка на Mac

Нужны macOS 14 или новее на Apple silicon, Xcode с инструментами командной строки, Swift 5.10+ и Rust 1.101.0 с поддержкой edition 2024 и цели `aarch64-apple-darwin`. Работай в нативном терминале. Проверь, что доступны `swift` и `cargo`.

```sh
git clone https://github.com/elaylama/DickTator.git
cd DickTator
./Build.command
open ./DickTator.app
```

Скрипт соберёт общее ядро из `Shared`, загрузит две модели из закреплённой ревизии Telegram Messenger, проверит SHA-256 и соберёт локально подписанный пакет. Архивы кешируются в `Vendor/Models`. Чтобы открыть проект в Xcode, сначала выполни `./Scripts/prepare.sh`, затем открой [Package.swift](Package.swift). Перед заменой локальной копии заверши приложение через меню.

## Изменения

- Создай отдельную ветку от актуальной `main`. Для внешнего вклада используй форк. Все обновления проходят через pull request в `main`.
- Опиши, что меняется и как воспроизвести результат. Проверь `swift test -c release` после подготовки зависимостей. При изменениях интерфейса запусти `./Scripts/check-ui.sh`. Для оптимизаций укажи результаты до и после в одинаковых условиях.
- Включай только нужные файлы. Используй синтетические данные и пустые тестовые документы. Исключи записи речи, переписку, личные пути, ключи подписи и журналы. Проверь почту автора и коммитера до отправки. Для приватности можно использовать GitHub noreply.
- При изменении поведения обнови обе версии README и соответствующие разделы [архитектуры](ARCHITECTURE.md) и [проверок](TESTING.md). Сохрани ручную отправку сообщений и защиту от повторной вставки.

## Синхронизация с GitVerse

Изменения проходят через [pull request на GitHub](https://github.com/elaylama/DickTator/pulls). Для чтения и сборки можно клонировать [копию на GitVerse](https://gitverse.ru/elay/DickTator).

```sh
git clone https://gitverse.ru/elay/DickTator.git
```

[Задача GitVerse CI](.gitverse/workflows/github-sync.yml) запускается каждый час на 38-й минуте. Её можно запустить вручную из [CI/CD](https://gitverse.ru/elay/DickTator/cicd) для ветки `main`. Она читает публичные ветки и теги GitHub, отправляет их одной атомарной операцией и сверяет SHA. Для записи используется временный доступ задачи к этому репозиторию.

Чтобы сохранить историю, задача пропускает удаления. При расхождении истории или замене тега Git отменяет всю отправку. Сверь обе стороны командами ниже, сохрани независимые изменения через PR на GitHub и повтори запуск. Обсуждения, PR и файлы релизов остаются на GitHub. Это сохраняет адрес проверки обновлений для уже установленных копий приложения.

```sh
git ls-remote --refs --heads --tags https://github.com/elaylama/DickTator.git | sort
git ls-remote --refs --heads --tags https://gitverse.ru/elay/DickTator.git | sort
```

## Выпуск

Следующие инструкции относятся к стабильным версиям для macOS.

Для каждого стабильного выпуска увеличивай CFBundleShortVersionString и CFBundleVersion в Resources/Info.plist. Обновляй NOTICE и обе инструкции. Тег должен совпадать с короткой версией с префиксом v, например v0.3 или v0.3.1. Сначала загрузи оба файла в черновик, затем опубликуй его как последний стабильный релиз. Проверь digest SHA-256 и размер DMG в GitHub API и выполни [проверку обновления](TESTING.md#проверка-обновлений). Для проверки в приложении нужен новый номер версии и полноценный релиз. Переиздание того же тега и отдельный коммит в main не подходят.

Команды в конце страницы собирают DMG в `.build/release-package` без замены рабочей копии. Для упаковки нужен Python 3 с venv. При сборке DMG Cargo сокращает пути в диагностике Rust. Если в исполняемом файле остаётся путь к папке сборки или домашнему каталогу, упаковка останавливается. Скрипт проверяет образ, подпись, содержимое и ссылку на «Программы». После слияния собери релиз из чистого состояния `main`, привяжи тег версии к проверенному коммиту и прикрепи `DickTator.dmg` и `DickTator.dmg.sha256` к GitHub Release. Сохрани эти имена для постоянных ссылок. Скачай опубликованный образ и сверь SHA-256.

## English

See [Windows x64](#windows-x64) above for the Windows build and verification steps.

Use a native Apple silicon shell on macOS 14 or newer with Xcode, its command-line tools, Swift 5.10+ and Rust 1.101.0 supporting edition 2024 and the `aarch64-apple-darwin` target. The build commands at the top download and verify pinned models, cache them in `Vendor/Models` and create a locally signed app. Quit the app before replacing it. For Xcode, run `./Scripts/prepare.sh` before opening [Package.swift](Package.swift).

Submit changes on [GitHub](https://github.com/elaylama/DickTator/pulls). [GitVerse CI](https://gitverse.ru/elay/DickTator/cicd) pulls all public branches and tags at minute 38 of every hour. You can also run the [workflow](.gitverse/workflows/github-sync.yml) manually on `main`. It checks the resulting commit IDs, keeps GitVerse-only refs and rejects the entire push on a history or tag conflict. Compare both remotes with the commands above before retrying. GitHub hosts pull requests, discussions and release assets so installed clients can keep using the same update URL.

Start a branch from current `main`, using a fork for external contributions. Submit changes by pull request. Describe the behavior, include reproduction steps and run `swift test -c release` after preparing the dependencies. For UI changes run `./Scripts/check-ui.sh`. For performance changes include comparable before and after results. Update both READMEs and relevant technical documentation. Keep message sending manual and prevent duplicate insertion.

Use synthetic data and blank test documents. Exclude recordings, messages, personal paths, signing credentials and logs. Check the author and committer addresses before pushing. Use GitHub noreply for privacy.

For a macOS release, use a clean checkout of the merged commit on `main` and Python 3 with venv. Cargo trims paths in Rust diagnostics for DMG builds. Packaging stops if the executable contains the build directory or home directory. The script builds a separate copy, verifies the image, signature, contents and Applications link, then writes both assets to `.build/release-package`. Tag the tested commit, upload `DickTator.dmg` and `DickTator.dmg.sha256` to GitHub Releases and verify a fresh download. Keep both names stable for the README links.

Increment CFBundleShortVersionString and CFBundleVersion for every stable release. Use the short version with a v prefix as the Git tag, for example v0.3.1. Upload both assets before publishing the latest stable release. Check GitHub’s SHA-256 digest and size against the DMG and run the [update test](TESTING.md#проверка-обновлений). Commits and reusing a tag do not trigger updates.

### DMG

```sh
python3 -m venv .build/dmg-env
.build/dmg-env/bin/python -m pip install dmgbuild==2.0.0
./Scripts/build-dmg.sh
```
