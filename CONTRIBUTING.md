# Разработка · Contributing

**Русский** · [English](#english)

## Сборка

Нужны macOS 14 или новее на Apple silicon, Xcode с инструментами командной строки, Swift 5.10+ и Rust с поддержкой edition 2024 и цели `aarch64-apple-darwin`. Работай в нативном терминале. Проверь, что доступны `swift` и `cargo`.

```sh
git clone https://github.com/elaylama/DickTator.git
cd DickTator
./Build.command
open ./DickTator.app
```

Скрипт загрузит две модели из закреплённой ревизии Telegram Messenger, проверит SHA-256 и соберёт локально подписанный пакет. Архивы кешируются в `Vendor/Models`. Чтобы открыть проект в Xcode, сначала выполни `./Scripts/prepare.sh`, затем открой [Package.swift](Package.swift). Перед заменой локальной копии заверши приложение через меню.

## Изменения

- Создай отдельную ветку от актуальной `main`. Для внешнего вклада используй форк. Все обновления проходят через pull request в `main`.
- Опиши, что меняется и как воспроизвести результат. Проверь `swift test -c release` после подготовки зависимостей. При изменениях интерфейса запусти `./Scripts/check-ui.sh`. Для оптимизаций укажи результаты до и после в одинаковых условиях.
- Включай только нужные файлы. Используй синтетические данные и пустые тестовые документы. Исключи записи речи, переписку, личные пути, ключи подписи и журналы. Проверь почту автора и коммитера до отправки. Для приватности можно использовать GitHub noreply.
- При изменении поведения обнови обе версии README и соответствующие разделы [архитектуры](ARCHITECTURE.md) и [проверок](TESTING.md). Сохрани ручную отправку сообщений и защиту от повторной вставки.

## Выпуск

Для каждого стабильного выпуска увеличивай CFBundleShortVersionString и CFBundleVersion в Resources/Info.plist. Обновляй NOTICE и обе инструкции. Тег должен совпадать с короткой версией с префиксом v, например v0.3 или v0.3.1. Сначала загрузи оба файла в черновик, затем опубликуй его как последний стабильный релиз. Проверь digest SHA-256 и размер DMG в GitHub API и выполни [проверку обновления](TESTING.md#проверка-обновлений). Для проверки в приложении нужен новый номер версии и полноценный релиз. Переиздание того же тега и отдельный коммит в main не подходят.

Команды в конце страницы собирают DMG в `.build/release-package` без замены рабочей копии. Для упаковки нужен Python 3 с venv. Скрипт проверяет образ, подпись, содержимое и ссылку на «Программы». После слияния собери релиз из чистого состояния `main`, привяжи тег версии к проверенному коммиту и прикрепи `DickTator.dmg` и `DickTator.dmg.sha256` к GitHub Release. Сохрани эти имена для постоянных ссылок. Скачай опубликованный образ и сверь SHA-256.

## English

Use a native Apple silicon shell on macOS 14 or newer with Xcode, its command-line tools, Swift 5.10+ and Rust supporting edition 2024 and the `aarch64-apple-darwin` target. The build commands at the top download and verify pinned models, cache them in `Vendor/Models` and create a locally signed app. Quit the app before replacing it. For Xcode, run `./Scripts/prepare.sh` before opening [Package.swift](Package.swift).

Start a branch from current `main`, using a fork for external contributions. Submit changes by pull request. Describe the behavior, include reproduction steps and run `swift test -c release` after preparing the dependencies. For UI changes run `./Scripts/check-ui.sh`. For performance changes include comparable before and after results. Update both READMEs and relevant technical documentation. Keep message sending manual and prevent duplicate insertion.

Use synthetic data and blank test documents. Exclude recordings, messages, personal paths, signing credentials and logs. Check the author and committer addresses before pushing. Use GitHub noreply for privacy.

For a release, use a clean checkout of the merged commit on `main` and Python 3 with venv. The script builds a separate copy, verifies the image, signature, contents and Applications link, then writes both assets to `.build/release-package`. Tag the tested commit, upload `DickTator.dmg` and `DickTator.dmg.sha256` to GitHub Releases and verify a fresh download. Keep both names stable for the README links.

Increment CFBundleShortVersionString and CFBundleVersion for every stable release. Use the short version with a v prefix as the Git tag, for example v0.3.1. Upload both assets before publishing the latest stable release. Check GitHub’s SHA-256 digest and size against the DMG and run the [update test](TESTING.md#проверка-обновлений). Commits and reusing a tag do not trigger updates.

### DMG

```sh
python3 -m venv .build/dmg-env
.build/dmg-env/bin/python -m pip install dmgbuild==2.0.0
./Scripts/build-dmg.sh
```
