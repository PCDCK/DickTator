import CoreAudio
import Foundation

struct Microphone: Equatable {
  let uid: String
  let name: String
  let id: AudioDeviceID

  static func available() -> [Microphone] {
    let system = AudioObjectID(kAudioObjectSystemObject)
    var address = AudioObjectPropertyAddress(
      mSelector: kAudioHardwarePropertyDevices,
      mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr, size > 0 else {
      return []
    }
    var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.stride)
    let result = ids.withUnsafeMutableBytes {
      AudioObjectGetPropertyData(system, &address, 0, nil, &size, $0.baseAddress!)
    }
    guard result == noErr else { return [] }
    return ids.compactMap { id in
      var input = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyStreams,
        mScope: kAudioDevicePropertyScopeInput, mElement: kAudioObjectPropertyElementMain)
      guard AudioObjectGetPropertyDataSize(id, &input, 0, nil, &size) == noErr, size > 0 else {
        return nil
      }
      func property(_ selector: AudioObjectPropertySelector) -> String? {
        var address = AudioObjectPropertyAddress(
          mSelector: selector,
          mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var value: Unmanaged<CFString>?
        var length = UInt32(MemoryLayout.size(ofValue: value))
        guard AudioObjectGetPropertyData(id, &address, 0, nil, &length, &value) == noErr else {
          return nil
        }
        return value?.takeRetainedValue() as String?
      }
      guard let name = property(kAudioObjectPropertyName),
        let uid = property(kAudioDevicePropertyDeviceUID), !uid.hasPrefix("DickTator.Tap.")
      else { return nil }
      return Microphone(uid: uid, name: name, id: id)
    }.sorted { $0.name < $1.name }
  }
}
