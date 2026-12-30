DickTator для Windows x64 · 0.4.0-preview.1

Распакуй весь ZIP в одну папку и открой DickTator.exe. Оставь рядом папки
Translations и Licenses. Интернет, установщик и права администратора не нужны.
Это предварительная сборка без подписи Authenticode.

Запись и субтитры
1. Выбери микрофон или отключи его. Чтобы записать приложение, запусти в нём
   звук, нажми «Обновить» и выбери нужный процесс. Можно добавить ещё один.
   Для изоляции процесса и его дочерних процессов нужна сборка Windows 20348
   или новее. Выбор «Весь звук Windows» захватывает устройство вывода по
   умолчанию целиком. Этот вариант нужно выбрать явно.
2. Для каждого источника укажи язык речи, RU или EN. Включи перевод, если
   нужен второй язык. До старта проверь разрешения и согласие участников.
3. Во вкладке «Запись» выбери папку. По умолчанию это DickTator в «Музыке».
   Нажми «Записать». Для каждой дорожки доступны уровень 25–200% и кнопка
   «Заглушить». Они меняют только запись и распознавание. Заглушённый
   источник остаётся подключённым, на дорожке будет тишина. Общая пауза
   вырезает отрезок из всех дорожек. После «Стоп» дождись завершения.
4. В отдельной папке сеанса появятся WAV для каждого источника, tracks.txt
   со списком дорожек и, если распознана речь, TXT, SRT и VTT. Дорожки длиннее
   часа разбиваются на части. При переводе двуязычного разговора ru.* и
   en.* содержат все реплики на одном языке. Проверь свободное место.
5. Вкладка «Субтитры» не сохраняет звук. Нажми «Поверх окон» для плавающих
   титров. Сохрани нужный текст перед новой сессией или выходом.

Файлы и перевод
• Перетащи локальный аудиофайл в окно или выбери его через «Файлы». Выбери
  язык речи и нажми «Распознать». Программа читает основную аудиодорожку.
  Поддерживаются WAV, MP3, FLAC и Opus. В M4A, MP4, WebM и OGG результат
  зависит от кодека.
• Во вкладке «Перевод» задай направление, введи текст и нажми «Перевести».
  Кнопка направления меняет языки местами и переносит готовый перевод во ввод.
• Можно скопировать текст или сохранить результат на диск. Буфер обмена может
  синхронизироваться средствами Windows. Проверяй важные имена и числа.

Диктовка
• Выбери язык, клавишу F8, F9 или F10 и микрофон. Поставь курсор в поле,
  удерживай клавишу, дождись «Слушаю», произнеси фразу и отпусти. Esc отменяет.
  Останови запись и субтитры, прежде чем использовать диктовку.
• Если фокус или доступность поля нельзя подтвердить, скопируй текст вручную
  в течение 30 секунд. Если видишь «Проверь вставку», сначала проверь поле.
  Можно отключить автовставку. Диктовка не сохраняет аудиофайлы.
• «Доступ к микрофону» открывает системные разрешения. Если клавиша занята,
  выбери другую. Перед переносом программы отключи запуск при входе.

Управление
Ctrl+1…5 меняет вкладки. Ctrl+Enter запускает или останавливает обработку.
Закрытие окна сворачивает приложение в трей. Во время записи в меню значка
есть пауза и остановка. Блокировка сеанса останавливает захват. Заверши
приложение через «Выйти» и дождись закрытия файлов перед извлечением диска.

DickTator for Windows x64 · 0.4.0-preview.1

Extract the entire ZIP and keep Translations and Licenses beside DickTator.exe.
This unsigned preview runs locally without an installer or administrator rights.

• Запись (Record). Select the microphone or switch it off. Play sound in an
  application, refresh and select its process. Each input has its own RU/EN
  spoken language and an optional translation to the other language. Up to two
  application process trees can be recorded on build 20348 or later. Explicit
  whole-system capture uses the default playback endpoint. Check consent and
  disk space before starting. The default location is Music\DickTator.
• Записать starts a recording. Pause removes the interval. Стоп finishes it.
  Per-source gain (25–200%) and mute affect recording and recognition only.
  Muted tracks stay connected and keep their timing with silence.
  Each session has a new folder with separate hourly WAV tracks, tracks.txt,
  and TXT, SRT and WebVTT files if speech was detected. For translated
  two-language sessions, ru.* and en.* also present the full conversation
  in each language.
• Субтитры (Captions). Live captions do not save audio. Поверх окон shows a
  floating caption panel. Save text before starting over or quitting.
• Файлы (Files). Drop or select local audio, choose the language and press
  Распознать. The default audio track is decoded. WAV, MP3, FLAC and Opus
  are supported. M4A, MP4, WebM and OGG support depends on the codec.
• Перевод (Translate). Choose the direction, enter text and press Перевести.
  Swapping languages reuses the last result as input. Copy or save the output.
  Clipboard history or sync can retain copied text. Check important details.
• Диктовка (Dictation). Stop other capture sessions first. Choose F8, F9 or
  F10, hold to speak and release to insert. Esc cancels. Turn off automatic
  insertion for manual copying. If the target is uncertain, copy the result
  within 30 seconds. Check the editor first to avoid inserting twice.
• Ctrl+1 through Ctrl+5 switch tabs. Ctrl+Enter starts or stops processing.
  Closing the window keeps the app running in the tray. Right-click its icon
  to pause, stop or quit. A session lock stops capture. Wait for pending writes
  before removing the drive. Disable launch at login before moving the app.
