"""Synthetic two-player verification for the portable Windows build. Hosted VM only."""
from pathlib import Path
import array, ctypes as C, json, math, os, subprocess, sys, time, wave
from ctypes import wintypes as W

if not (os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT")=="github-hosted"
        and os.getenv("GITHUB_REPOSITORY")=="PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR")=="PCDCK"
        and os.getenv("GITHUB_REF")=="refs/heads/qa/studio-audio-preview.1"):
    raise RuntimeError("Only for the disposable hosted runner")
import winsound

sys.stdout.reconfigure(encoding="utf-8",line_buffering=True)
temp=Path(os.environ["RUNNER_TEMP"])/"two-signals"
temp.mkdir(exist_ok=True)
freq=[520,1380]
if len(sys.argv)==3 and sys.argv[1]=="tone":
    lane=int(sys.argv[2])
    hz=freq[lane]
    tone=temp/f"tone-{lane}.wav"
    rate=48000
    with wave.open(str(tone),"wb") as f:
        f.setparams((2,2,rate,0,"NONE","NONE"))
        data=array.array("h",(int(2400*math.sin(math.tau*hz*i/rate)) for i in range(rate) for ch in range(2)))
        f.writeframes(data.tobytes())
    def play():
        winsound.PlaySound(str(tone),winsound.SND_FILENAME|winsound.SND_ASYNC|winsound.SND_LOOP|winsound.SND_NODEFAULT)
    play()
    limit=time.monotonic()+60
    (temp/f"ready-{lane}").touch()
    while not (temp/'speak').exists():
        time.sleep(.03)
        if time.monotonic()>limit:sys.exit(1)
    winsound.PlaySound(None,0)
    time.sleep(.5)
    winsound.PlaySound(str(temp/f"speech-{lane}.wav"),winsound.SND_FILENAME|winsound.SND_NODEFAULT)
    time.sleep(1)
    play()
    (temp/f"played-{lane}").touch()
    while time.monotonic()<limit and not (temp/'done').exists():time.sleep(.15)
    winsound.PlaySound(None,0)
    sys.exit(0)

user=C.WinDLL("user32",use_last_error=True)
Enum=C.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
def func(name,result,*args):
    f=getattr(user,name)
    f.argtypes=args
    f.restype=result
    return f
enum=func('EnumWindows',W.BOOL,Enum,W.LPARAM)
child=func('GetDlgItem',W.HWND,W.HWND,C.c_int)
visible=func('IsWindowVisible',W.BOOL,W.HWND)
enabled=func('IsWindowEnabled',W.BOOL,W.HWND)
owner=func('GetWindowThreadProcessId',W.DWORD,W.HWND,C.POINTER(W.DWORD))
send=func('SendMessageTimeoutW',C.c_ssize_t,W.HWND,W.UINT,W.WPARAM,W.LPARAM,W.UINT,W.UINT,C.POINTER(C.c_ssize_t))
music=C.create_unicode_buffer(1024)
assert C.windll.shell32.SHGetFolderPathW(None,0x000d,None,0,music)==0
root=Path(music.value)/"DickTator"
assert not root.exists() or not list(root.glob('*/session.dicktator'))
players=[]
app=None
main=None
def owned(h):
    ident=W.DWORD()
    return bool(h and owner(h,C.byref(ident)) and ident.value==app.pid)
def find():
    known=[]
    @Enum
    def visit(h,l):
        if owned(h) and visible(h) and child(h,410):known.append(h)
        return True
    enum(visit,0)
    return next(iter(known),None)
def wait(fn,label,limit=25):
    deadline=time.monotonic()+limit
    while time.monotonic()<deadline:
        assert app is None or app.poll() is None,"app closed"
        assert all(p.poll() is None for p in players),"player exited"
        result=fn()
        if result:return result
        time.sleep(.07)
    if main:print("UI timeout",read(413),read(414),read(416),read(456))
    raise TimeoutError(label)
def control(i):
    h=child(main,i) if i else main
    assert owned(h),i
    return h
def message(i,m,w=0,l=0):
    r=C.c_ssize_t()
    if not send(control(i),m,w,l,2,6000,C.byref(r)):raise RuntimeError((i,m,C.get_last_error()))
    return r.value
def read(i):
    buf=C.create_unicode_buffer(4096)
    message(i,13,len(buf),C.addressof(buf))
    return buf.value
def ready(i):return visible(control(i)) and enabled(control(i))
def click(i):
    wait(lambda:ready(i),f"button {i}")
    message(i,245)
def choose(i,index):
    assert ready(i)
    assert message(i,0x14e,index)==index
    message(0,0x111,i|(1<<16),control(i))
def app_choice(i,pid):
    for k in range(message(i,0x146)):
        buf=C.create_unicode_buffer(2048)
        assert 0<=message(i,0x149,k)<len(buf)
        message(i,0x148,k,C.addressof(buf))
        if buf.value.endswith(" · "+str(pid)):return k
    return None
def measure(path,own,other):
    with wave.open(str(path),'rb') as f:
        assert f.getnchannels()==2 and f.getsampwidth()==2 and f.getframerate()==48000
        count=f.getnframes()
        raw=array.array("h",f.readframes(count))
        assert len(raw)==2*count
    # Fixed 100 ms windows in the initial pair of tones, before any speech.
    size=4800
    def level(samples,hz):
        phase=math.tau*hz/48000
        return 2*math.hypot(sum(v*math.cos(phase*i) for i,v in enumerate(samples)),sum(v*math.sin(phase*i) for i,v in enumerate(samples)))/size
    for ch in (0,1):
        pcm=raw[ch::2]
        tones=[(level(pcm[i:i+size],own),level(pcm[i:i+size],other)) for i in range(size*2,size*13,size)]
        a=max(x[0] for x in tones)
        b=max(x[1] for x in tones)
        print(f"Measured {path.name} channel {ch+1}: {own} Hz {a:.4f}, {other} Hz {b:.4f}")
        assert a>10 and a>10*b and sum(x[0]>10 for x in tones)>=6
    return count

try:
    for i in range(2):
        assert (temp/f"speech-{i}.wav").stat().st_size>20000
        players.append(subprocess.Popen([sys.executable,__file__,"tone",str(i)]))
    wait(lambda:all((temp/f"ready-{i}").exists() for i in range(2)),"players")
    app=subprocess.Popen([str(Path("dist/preview/DickTator.exe").absolute())])
    main=wait(find,'Studio window')
    click(400)
    choose(423,0)
    click(422)
    for lane,player in enumerate(players):
        ctl=424+lane
        wait(lambda:ready(ctl),"source row")
        index=app_choice(ctl,player.pid)
        if index is None:
            click(421)
            index=app_choice(ctl,player.pid)
        assert index is not None, "active process missing"
        choose(ctl,index)
        click(433+2*lane)
        print(f"Player: {read(ctl)} · {freq[lane]} Hz")
    assert message(423,0x147)==0
    for lane,p in enumerate(players):
        ctl=424+lane
        assert message(ctl,0x147)==app_choice(ctl,p.pid)
    click(416)
    wait(lambda:ready(417),"recording active")
    time.sleep(2.35)
    print("Recorded",read(413),read(414),read(456))
    (temp/"speak").touch()
    wait(lambda:all((temp/f"played-{i}").exists() for i in range(2)),"two speech files played",20)
    time.sleep(1.5)
    click(416)
    wait(lambda:ready(416) and ready(421) and read(416)=="Записать","recording stopped")
    print("Final recording state",read(413),read(414),read(456))
    print(read(455))
    click(117)
    assert app.wait(timeout=15)==0
    (temp/"done").touch()
    for p in players:assert p.wait(timeout=5)==0
    project,=root.glob("*/session.dicktator")
    state=json.loads(project.read_text(encoding="utf8"))
    assert len(state["tracks"])==2
    counts=[measure(project.parent/f"track-0{i+1}.wav",freq[i],freq[1-i]) for i in range(2)]
    assert counts[0]==counts[1]
    print("Isolated two simultaneous process signals in both channels of both WAV files")
    keywords=[["hello","weather","recognition"],["london","train","message"]]
    for i in range(2):
        track=state["tracks"][i]
        assert track["name"].endswith(" · "+str(players[i].pid)) and track["language"]=="en",track
        cues=[c for c in state['cues'] if c['track']==i]
        original=' '.join(c['original'].lower() for c in cues)
        translated=' '.join(c['translated'] for c in cues)
        print(f"Cues {i+1} original {original}")
        print(f"Cues {i+1} translation {translated}")
        assert any(k in original for k in keywords[i]) and not any(k in original for k in keywords[1-i])
        assert any('а'<=c<='я' for c in translated.lower())
    print("Isolated the two speakers and translated their speech in the unmodified Windows ZIP")
finally:
    (temp/"done").touch()
    for p in players+[app]:
        if p and p.poll() is None:
            p.terminate()
            p.wait(timeout=5)
