import AVFoundation
import Core
import Foundation

// Test-only executable. All input is synthetic and stays in memory.
let english = CommandLine.arguments.contains("--english")
let locale = english ? "en-US" : "ru-RU"
let corpus =
  english
  ? [
    "Hello, how are you?",
    "Let's talk about the new version tomorrow.",
    "I need to check my calendar.",
    "Please open the window.",
    "The meeting starts at ten in the morning.",
    "You can call me later.",
    "What time is it?",
    "Please review the changes on GitHub.",
    "Try it on a MacBook Pro.",
    "This message stays on your computer.",
  ]
  : [
    "Привет, как дела?",
    "Хорошо, договорились.",
    "Завтра буду дома.",
    "Напомни мне позвонить маме.",
    "Давай перенесём встречу на завтра и обсудим новую версию приложения.",
    "Ты уже выходишь?",
    "Большое спасибо за помощь!",
    "Купи молоко, хлеб и яблоки.",
    "Не забудь взять с собой ключи.",
    "Вечером я хочу прогуляться по набережной.",
    "Слушай, ну я даже не знаю.",
    "Мы уже почти приехали.",
    "Нужно проверить настройки микрофона.",
    "Когда закончится дождь?",
    "Отправь пожалуйста адрес.",
    "Я буду через десять минут.",
    "Увидимся в пятницу.",
    "Сколько стоит билет до Москвы?",
    "Давай я перезвоню попозже.",
    "Всё получилось!",
    "Сегодня на уроке читали стихи Пушкина.",
    "Мария будет на встрече.",
    "Меня зовут Алиса.",
    "Анна и Дмитрий едут в Санкт-Петербург.",
    "Встретимся у станции метро Пушкинская.",
    "Открой Telegram и проверь сообщения.",
    "Новая версия Safari уже доступна.",
    "Я использую MacBook Pro каждый день.",
    "Создай задачу на GitHub.",
    "Проверь настройки Safari и Google Chrome.",
    "Мы пишем на Swift и Rust.",
    "Добавь проверку API и перезапусти сервер.",
    "Сборка проекта в Xcode завершилась.",
    "Микрофон подключён по Bluetooth.",
    "Данные хранятся в базе данных.",
    "Двадцать третьего апреля две тысячи двадцать шестого года.",
    "Встреча в восемнадцать тридцать.",
    "Сейчас без четверти два.",
    "Переведи три тысячи пятьсот рублей.",
    "Цена выросла на пятнадцать процентов.",
    "Запиши номер сорок два.",
    "Заказ будет готов первого января.",
    "Завтра в девять утра начнётся совещание.",
    "Я купил два килограмма яблок за двести рублей.",
    "Быстрая речь иногда вызывает ошибки при распознавании текста.",
    "Пожалуйста проверь все изменения и напиши мне когда закончишь.",
    "Я говорю очень тихо.",
    "На улице шумят машины.",
    "Давай обсудим это завтра.",
    "Если погода будет хорошая, мы поедем в парк, а после обеда вернёмся домой, приготовим ужин и посмотрим новый фильм.",
    "Первая часть закончилась. Теперь вторая часть.",
  ]
enum Failure: Error { case noVoice, empty }
let speaker = AVSpeechSynthesizer()
func speech(_ text: String, fast: Bool = false) throws -> [Float] {
  guard let voice = AVSpeechSynthesisVoice(language: locale) else { throw Failure.noVoice }
  let utterance = AVSpeechUtterance(string: text)
  utterance.voice = voice
  utterance.rate = fast ? 0.62 : 0.48
  let done = DispatchSemaphore(value: 0)
  var samples = [Float]()
  var converter: PCMConverter?
  var problem: Error?
  speaker.write(utterance) { raw in
    do {
      guard let input = raw as? AVAudioPCMBuffer, input.frameLength > 1 else {
        if let converter { samples += try converter.convert(nil) }
        done.signal()
        return
      }
      if converter == nil { converter = try PCMConverter(input.format) }
      samples += try converter!.convert(input)
    } catch {
      problem = error
      done.signal()
    }
  }
  let deadline = Date().addingTimeInterval(20)
  while done.wait(timeout: .now()) != .success {
    if Date() > deadline {
      print("Timeout:", samples.count)
      throw Failure.empty
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.01))
  }
  if let problem { throw problem }
  guard let first = samples.firstIndex(where: { abs($0) > 0.002 }),
    let last = samples.lastIndex(where: { abs($0) > 0.002 })
  else { throw Failure.empty }
  return Array(samples[max(first - 640, 0)...last]) + Array(repeating: 0, count: 1600)
}

func now() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e6 }
func footprint() -> UInt64 {
  var info = task_vm_info_data_t()
  var count = mach_msg_type_number_t(
    MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size)
  let size = Int(count)
  let result = withUnsafeMutablePointer(to: &info) {
    $0.withMemoryRebound(to: integer_t.self, capacity: size) {
      task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
    }
  }
  return result == KERN_SUCCESS ? info.phys_footprint / 1024 : 0
}
func q(_ times: [Double], _ p: Double) -> String {
  guard !times.isEmpty else { return "—" }
  return String(format: "%.1f", times.sorted()[Int(ceil(Double(times.count) * p)) - 1])
}
func words(_ s: String) -> [String] {
  s.lowercased().replacingOccurrences(of: "ё", with: "е")
    .split(whereSeparator: { !$0.isLetter && !$0.isNumber }).map(String.init)
}
func distance(_ a: [String], _ b: [String]) -> Int {
  var prev = Array(0...b.count)
  for (i, x) in a.enumerated() {
    var line = [i + 1]
    for (j, y) in b.enumerated() {
      line.append(min(line[j] + 1, prev[j + 1] + 1, prev[j] + (x == y ? 0 : 1)))
    }
    prev = line
  }
  return prev.last!
}
func trial(_ model: TinyASREngine, _ audio: [Float]) throws -> (String, Double?, Double, Double) {
  let start = now()
  let session = try model.makeSession(
    language: english ? .english : .russian,
    prime: !CommandLine.arguments.contains("--no-pad"))
  var first: Double?
  for i in stride(from: 0, to: audio.count, by: 800) {
    let end = min(i + 800, audio.count)
    let chunk = Array(audio[i..<end])
    let t = now()
    if let draft = try session.push(chunk), !draft.isEmpty, first == nil {
      first = Double(end) / 16 + (now() - t)
    }
  }
  let finish = now()
  let text = try session.finish()
  let end = now()
  return (text, first, end - finish, end - start)
}

func run() throws {
  let root = URL(fileURLWithPath: ".build/Models")
  let tune = CommandLine.arguments.contains("--tune")
  let stress = CommandLine.arguments.contains("--stress")
  let quick = CommandLine.arguments.contains("--quick") || stress
  print("System voice", AVSpeechSynthesisVoice(language: locale)?.name ?? "—")
  var clips = [[Float]]()
  for (i, s) in corpus.prefix(quick ? 2 : tune ? 10 : corpus.count).enumerated() {
    var samples = try speech(s, fast: i == 44 || i == 45)
    if i == 46 { samples = samples.map { $0 * 0.08 } }
    if i == 47 {
      var seed: UInt64 = 781
      for j in samples.indices {
        seed = seed &* 6_364_136_223_846_793_005 &+ 1
        samples[j] += (Float(seed >> 40) / 16_777_216 - 0.5) * 0.025
      }
    }
    if i == 50 {
      samples = try speech("Первая часть закончилась.") + Array(repeating: 0, count: 40000)
      samples += try speech("Теперь вторая часть.")
    }
    clips.append(samples)
  }
  for n: UInt32 in tune ? [1, 2, 4, 6, 8] : [TinyASREngine.threads] {
    let t = now()
    let model = try TinyASREngine(directory: root, threads: n)
    try model.warmUp()
    let load = now() - t
    if stress {
      for i in 1...100 {
        let result = try autoreleasepool { try trial(model, clips[i % 2]) }
        if result.0.isEmpty { throw Failure.empty }
        if i % 10 == 0 { print("sessions", i, "footprint KiB", footprint()) }
      }
      return
    }
    var totals = [Double]()
    var finals = [Double]()
    var firsts = [Double]()
    var errors = 0
    var count = 0
    var exact = 0
    for _ in 0..<(tune ? 3 : 1) {
      for (i, audio) in clips.enumerated() {
        let (result, first, finish, total) = try trial(model, audio)
        if !tune { print(i + 1, result, "|", q([finish], 1)) }
        totals.append(total)
        finals.append(finish)
        if let first { firsts.append(first) }
        let reference = words(corpus[i])
        let d = distance(reference, words(result))
        errors += d
        count += reference.count
        if d == 0 { exact += 1 }
      }
    }
    print(
      "threads=\(n) N=\(totals.count) load+warm=\(q([load],1)) ms total50/95=\(q(totals,0.5))/\(q(totals,0.95)) finish50/95=\(q(finals,0.5))/\(q(finals,0.95)) draft50/95=\(q(firsts,0.5))/\(q(firsts,0.95)) drafts=\(firsts.count) errors=\(errors)/\(count) exact=\(exact)"
    )
    if exact == 0 { throw Failure.empty }
  }
}
do { try run() } catch {
  print("Проверка не пройдена", error)
  exit(1)
}
