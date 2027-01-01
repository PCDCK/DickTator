"""Synthetic two-player verification for the portable Windows build. Hosted VM only."""
from pathlib import Path
import array, ctypes as C, json, math, os, subprocess, sys, time, wave
from ctypes import wintypes as W

if not (os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT")=="github-hosted"
        and os.getenv("GITHUB_REPOSITORY")=="PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR")=="PCDCK"
        and os.getenv("GITHUB_REF")=="refs/heads/qa/studio-audio-0.5.0-preview.2"):
    raise RuntimeError("Only for the disposable hosted runner")
import winsound

sys.stdout.reconfigure(encoding="utf-8",line_buffering=True)
temp=Path(os.environ["RUNNER_TEMP"])/"equipment-verify"
output=Path('sound-kit')/'DickTator-AudioCheck'
freq=[520,1380]
if len(sys.argv)==3 and sys.argv[1]=="tone":
    lane=int(sys.argv[2])
    assert lane in [0,1]
    filename=output/('A-520.wav' if lane==0 else 'B-1380.wav')
    assert filename.is_file()
    winsound.PlaySound(str(filename.resolve()),winsound.SND_FILENAME|winsound.SND_NODEFAULT|winsound.SND_ASYNC)
    (temp/f"ready-{lane}").touch()
    limit=time.monotonic()+60
    while time.monotonic()<limit and not (temp/f"finish-{lane}").exists():time.sleep(0.05)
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
previous=set(root.glob('*/session.dicktator'))
players=[]
ended=set()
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
        assert all(p.pid in ended or p.poll() is None for p in players),"player exited"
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
def ready(i):
    h=child(main,i)
    return bool(owned(h) and visible(h) and enabled(h))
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
try:
    temp.mkdir(exist_ok=False)
    for i in range(2):
        players.append(subprocess.Popen([sys.executable,__file__,"tone",str(i)]))
    wait(lambda:all((temp/f"ready-{i}").exists() for i in range(2)), "players")
    time.sleep(.4)
    app=subprocess.Popen([str(Path("dist/preview/DickTator.exe").absolute())])
    main=wait(find,'compact dictation')
    assert ready(304) and not visible(control(400))
    click(304)
    wait(lambda:ready(400) and ready(421),"Studio ready")
    click(400)
    # Button notifications are queued. Do not race an in-progress page
    # refresh by modifying the combo box behind the UI's back.
    wait(lambda:ready(436) and read(436)=="Выкл.","microphone toggle visible")
    click(436)
    wait(lambda:read(436)=="Вкл." and message(423,0x147)==0
         and read(423)=="Микрофон выключен","microphone confirmed off")
    for lane,player in enumerate(players):
        if lane:
            click(422)
        ctl=424+lane
        wait(lambda:ready(ctl),"source row")
        if app_choice(ctl,player.pid) is None:
            click(421)
        wait(lambda:app_choice(ctl,player.pid) is not None,"active source appears")
        index=app_choice(ctl,player.pid)
        choose(ctl,index)
        wait(lambda:ready(433+2*lane) and message(ctl,0x147)==index,"source selected")
        click(433+2*lane)
        wait(lambda:message(433+2*lane,240)==1,"English selected")
        print(f"Player: {read(ctl)} · {freq[lane]} Hz")
    assert message(423,0x147)==0 and read(436)=="Вкл.",(read(423),read(436))
    for lane,p in enumerate(players):
        ctl=424+lane
        assert message(ctl,0x147)==app_choice(ctl,p.pid)
    click(416)
    wait(lambda:ready(417),"started")
    time.sleep(3.75)
    click(473)
    wait(lambda:read(473)=="Включить","muted")
    time.sleep(2.05)
    click(473)
    wait(lambda:read(473)=="Заглушить","unmuted")
    time.sleep(3.25)
    click(417)
    wait(lambda:read(417)=="Продолжить","pause")
    t=time.monotonic()
    held=read(414)
    time.sleep(2.01)
    assert held==read(414)
    click(417)
    wait(lambda:read(417)=="Пауза","resume")
    print("Observed pause",round(time.monotonic()-t,3))
    time.sleep(3.75)
    ended.add(players[1].pid)
    (temp/"finish-1").touch()
    assert players[1].wait(timeout=5)==0
    wait(lambda:ready(421) and ready(416) and read(416)=="Записать","automatic stop after closing B",10)
    assert "Источник звука отключён" in read(456),read(456)
    new,=set(root.glob('*/session.dicktator'))-previous
    directory=new.parent
    doc=json.loads(new.read_text(encoding='utf8'))
    assert len(doc['tracks'])==2 and 11600<=doc['duration_ms']<=14500,doc['duration_ms']
    assert players[0].poll() is None
    print("Closed B while A continued, source-loss status and automatic stop OK")
    message(0,0x111,117,0)
    assert app.wait(timeout=10)==0
    (temp/"finish-0").touch()
    assert players[0].wait(timeout=5)==0
    subprocess.run(['node',str(Path(__file__).with_name('readback.cjs')),str(output),str(directory)],check=True)
finally:
    for p in players+[app]:
        if p and p.poll() is None:
            p.terminate()
            p.wait(timeout=5)
