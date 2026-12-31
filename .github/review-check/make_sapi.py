from pathlib import Path
import array,math,struct,sys,wave,os
if os.getenv('RUNNER_ENVIRONMENT')!='github-hosted' or os.getenv('GITHUB_REPOSITORY')!='PCDCK/DickTator' or os.getenv('GITHUB_REF')!='refs/heads/qa/studio-ui-0.5':
    raise RuntimeError("Only for the disposable hosted runner")
def english(path):
    with wave.open(str(path), "rb") as f:
        assert f.getnchannels() == 1 and f.getsampwidth() == 2
        samples = array.array("h", f.readframes(f.getnframes()))
        rate = f.getframerate()
    # A uniform time base for the speech fixture only. The real
    # Win32 players subsequently render through the OS audio stack.
    data = []
    for i in range((len(samples) - 1) * 16000 // rate):
        j, frac = divmod(i * rate, 16000)
        data.append(samples[j] + (samples[j + 1] - samples[j]) * frac / 16000)
    return data



def pcm(values):
    peak = max(map(abs, values))
    assert math.isfinite(peak) and peak > 0
    # Keep the consonants, remove artificial lead/tail silence.
    left = next(j for j, v in enumerate(values) if abs(v) >= peak * .005)
    right = next(j for j, v in enumerate(reversed(values)) if abs(v) >= peak * .005)
    values = values[max(0, left - 512):len(values) - max(0, right - 512)]
    return array.array("h", (round(v * 18000 / peak) for v in values)).tobytes()



Path("sapi.pcm").write_bytes(pcm(english(Path(os.environ["RUNNER_TEMP"])/"sapi"/"speech-0.wav")))
print("Speech synthesized on this runner",Path("sapi.pcm").stat().st_size//32,"ms")
