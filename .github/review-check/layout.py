"""Windows layout and color check for the portable Windows build. Hosted VM only."""
from pathlib import Path
import array, ctypes as C, json, math, os, subprocess, sys, time, wave
from ctypes import wintypes as W

if not (os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT")=="github-hosted"
        and os.getenv("GITHUB_REPOSITORY")=="PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR")=="PCDCK"
        and os.getenv("GITHUB_REF")=="refs/heads/qa/studio-ui-0.5"):
    raise RuntimeError("Only for the disposable hosted runner")
import random,struct,zlib
sys.stdout.reconfigure(encoding='utf-8',line_buffering=True)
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
    if main:print("UI timeout", [(i,read(i)) for i in [104,410,413,414,416,456] if child(main,i)])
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
def ready(i):return child(main,i) and visible(control(i)) and enabled(control(i))
def click(i):
    wait(lambda:ready(i),f"button {i}")
    message(i,245)
def choose(i,index):
    assert ready(i)
    assert message(i,0x14e,index)==index
    message(0,0x111,i|(1<<16),control(i))

en=os.getenv("DICKTATOR_UI_LANGUAGE")=="en"
prefix="en-" if en else ""
test=Path(os.environ['RUNNER_TEMP'])/('Podcast planning' if en else 'Подготовка подкаста')
test.mkdir(exist_ok=False)
project=test/'session.dicktator'
tracks=[dict(name="Microphone" if en else "Микрофон",language="auto"),dict(name="Player",language="auto")]
cues=[]
for track,start,end,original,translated in [
    (0,2000,7100,"Проверим оба микрофона.","Let's check both microphones."),
    (1,11200,16000,"I can hear you clearly.","Я тебя хорошо слышу."),
    (0,20800,26100,"Сначала запишем вступление.","Let's record the introduction first."),
    (1,30000,35400,"I'll send you the script.","Я пришлю тебе сценарий."),
]:
    cues.append(dict(track=track,language=("ru","en")[track],start=start,end=end,original=original,translated=translated))
text=json.dumps(dict(version=2,audio=True,duration_ms=37000,tracks=tracks,cues=cues),ensure_ascii=False)
project.write_text(text,encoding='utf8')
# Deterministic test envelopes. No microphone, other windows or playback.
rng=random.Random(507)
for track in range(2):
    samples=array.array('h',[0])*(37*16000)
    for cue in cues:
        if cue['track']!=track:continue
        start=cue['start']
        while start<cue['end']:
            n=min(cue['end']-start,rng.randint(145,440))
            scale=rng.uniform(.04,.70)
            for i in range(n*16):
                t=i/(n*16)
                s=math.sin(math.pi*t)**.6
                samples[start*16+i]=int(32000*scale*s*math.sin(2*math.pi*(175+track*90)*i/16000)*(.55+.45*math.cos(48*t)))
            start+=n+rng.randint(0,50)
    with wave.open(str(test/f'track-0{track+1}.wav'),'wb') as out:
        out.setparams((1,2,16000,0,'NONE','NONE'))
        out.writeframes(samples.tobytes())

# Render only this process's client area. No desktop grab or screen DC.
gdi=C.WinDLL('gdi32',use_last_error=True)
def g(name,result,*args):
    f=getattr(gdi,name)
    f.argtypes=args
    f.restype=result
    return f
rect=func('GetClientRect',W.BOOL,W.HWND,C.POINTER(W.RECT))
wr=func('GetWindowRect',W.BOOL,W.HWND,C.POINTER(W.RECT))
sizing=func('SetWindowPos',W.BOOL,W.HWND,W.HWND,W.INT,W.INT,W.INT,W.INT,W.UINT)
copy=func('PrintWindow',W.BOOL,W.HWND,W.HDC,W.UINT)
create_dc=g('CreateCompatibleDC',W.HDC,W.HDC)
create_dib=g('CreateDIBSection',W.HANDLE,W.HDC,C.c_void_p,W.UINT,C.POINTER(C.c_void_p),W.HANDLE,W.DWORD)
select=g('SelectObject',W.HANDLE,W.HDC,W.HANDLE)
delete=g('DeleteObject',W.BOOL,W.HANDLE)
release=g('DeleteDC',W.BOOL,W.HDC)
def png(tag,body):
    return struct.pack('>I',len(body))+tag+body+struct.pack('>I',zlib.crc32(tag+body)&0xffffffff)
def snapshot(label):
    h=control(0)
    assert owned(h)
    b=W.RECT()
    assert rect(h,C.byref(b))
    width,height=b.right,b.bottom
    assert 395<=width<=2400 and 380<=height<=1680
    dc=create_dc(None)
    assert dc
    bits=C.c_void_p()
    header=struct.pack('<IiiHHIIiiII',40,width,-height,1,32,0,0,0,0,0,0)
    handle=create_dib(dc,header,0,C.byref(bits),None,0)
    assert handle and bits.value
    old=select(dc,handle)
    try:
        assert copy(h,dc,3)
        data=C.string_at(bits,width*height*4)
    finally:
        select(dc,old);delete(handle);release(dc)
    stride=4*width
    rows=bytearray()
    for i in range(height):
        rgb=bytearray(width*3)
        src=data[i*stride:i*stride+stride]
        for c in range(3):rgb[c::3]=src[2-c::4]
        rows.extend(b'\0');rows.extend(rgb)
    result=b'\x89PNG\r\n\x1a\n'+png(b'IHDR',struct.pack('>IIBBBBB',width,height,8,2,0,0,0))+png(b'IDAT',zlib.compress(rows,9))+png(b'IEND',b'')
    assert len(result)>9000
    Path('shots',prefix+label+'.png').write_bytes(result)
    print(label,width,height,len(result),len(set(data)))
    return data
try:
    user.SetProcessDPIAware()
    exe=Path("dist/preview/DickTator.exe").absolute()
    assert exe.is_file()
    app=subprocess.Popen([str(exe),str(project)])
    main=wait(find,'app')
    wait(lambda:ready(442) and ready(529) and "сценарий" in read(455),"waveforms")
    Path("shots").mkdir(exist_ok=True)
    source=read(455)
    assert "RU" in source and "EN" in source
    before=snapshot("initial")
    def scrub(percent):
        box=W.RECT()
        assert rect(control(442),C.byref(box))
        x=box.right*percent//100
        y=box.bottom//2
        message(442,0x201,1,(y<<16)|(x//2))
        message(442,0x200,1,(y<<16)|x)
        message(442,0x202,0,(y<<16)|x)
        wait(lambda:abs(message(442,1024)-percent*100)<350,"seek")
        time.sleep(.45)
    scrub(64)
    print(read(443))
    assert '00:00:23' in read(443) and read(455)==source
    focused=snapshot("review")
    assert before!=focused
    # The colored background is inside the native Rich Edit timestamp.
    # Query relative coordinates for that control, never sample the desktop.
    c=W.RECT();r=W.RECT()
    assert wr(control(455),C.byref(c)) and rect(main,C.byref(r))
    mapper=func('MapWindowPoints',W.INT,W.HWND,W.HWND,C.c_void_p,W.UINT)
    mapper(None,main,C.byref(c),2)
    def stamp_pixels(raw):
        def samples():
            for y in range(max(0,c.top),min(c.bottom,r.bottom)):
                for x in range(max(0,c.left),min(c.left+68,r.right)):
                    yield raw[4*(y*r.right+x):4*(y*r.right+x)+3]
        return list(samples())
    delta=sum(a!=b for a,b in zip(stamp_pixels(before),stamp_pixels(focused)))
    print('Changed pixels in timestamp gutter', delta)
    message(455,0xb1,12,19)
    assert message(455,0xb0)==(19<<16)|12
    scrub(87)
    assert message(455,0xb0)==(19<<16)|12 and read(455)==source
    message(455,0xb1,0,0)
    click(530)
    wait(lambda:message(444,0x147)==2,"second track")
    time.sleep(.3);snapshot("solo")
    click(530)
    win=W.RECT();r=W.RECT()
    assert wr(main,C.byref(win)) and rect(main,C.byref(r))
    fw=win.right-win.left-r.right
    fh=win.bottom-win.top-r.bottom
    for width,height in [(872,636),(884,650),(1120,768),(990,704)]:
        assert sizing(main,None,0,0,width+fw,height+fh,6)
        time.sleep(.4)
        assert read(455)==source
        snapshot("review-"+str(width))
    scrub(64)
    snapshot("review-final")
    # This script refuses to run outside this single ephemeral GitHub-hosted job.
    # Change HKCU only for the disposable account. Restore the original value even on failure.
    import winreg
    path=r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
    keyname="AppsUseLightTheme"
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER,path,0,winreg.KEY_READ|winreg.KEY_SET_VALUE) as prefs:
        try:
            previous=winreg.QueryValueEx(prefs,keyname)
        except FileNotFoundError:
            previous=None
        try:
            for mode,color in [(0,'dark'),(1,'light')]:
                message(455,0xb1,12,19)
                assert message(455,0xb0)==(19<<16)|12
                winreg.SetValueEx(prefs,keyname,0,winreg.REG_DWORD,mode)
                message(0,0x31a)
                time.sleep(.6)
                active=message(455,0xb0)
                print(color,'selection after theme change',active&65535,active>>16)
                assert active==(19<<16)|12
                assert read(455)==source
                message(455,0xb1,0,0)
                current=snapshot("timeline-"+color)
                pixels=current.count(bytes.fromhex("34211e" if not mode else "ffffff"))
                print(color,'surface coverage',pixels)
                assert pixels>8000
                assert read(535)==("Locate" if en else "К фразе") and ready(535)
                click(535)
                wait(lambda:message(455,0xb0)&65535>40,"jump to third cue")
                clicked=message(455,0xb0)
                assert (clicked>>16)-(clicked&65535)==8 and read(455)==source
                assert "00:00:23" in read(443)
                print(color, "located timestamp", clicked&65535, clicked>>16)
                snapshot("located-"+color)
                click(510)
                wait(lambda:ready(537) and ready(536) and read(519) and read(521),"editor and language pair")
                original=read(519)
                translation=read(521)
                source_language=536 if message(536,0xf0)==1 else 537
                target_language=1073-source_language
                assert message(source_language,0xf0)==1 and message(target_language,0xf0)==0
                time.sleep(.32)
                snapshot("editor-"+color)
                click(target_language)
                wait(lambda:ready(517) and message(target_language,0xf0)==1 and read(520).endswith("RU" if target_language==537 else "EN"),"change only this cue's language")
                assert original==read(519) and translation==read(521)
                click(517)
                wait(lambda:message(source_language,0xf0)==1 and not ready(517),"undo language correction")
                assert original==read(519) and translation==read(521)
                click(523)
                wait(lambda:ready(510) and read(455)==source,"close editor without modifying the project")
                scrub(64)
                print(color, "editor language and undo", original, translation)
                message(455,0xb1,0,0)
                for page in [400,401,403,404,402]:
                    click(page)
                    time.sleep(.65)
                    if page in (400,401):
                        assert ready(483) and read(483)==("Auto" if en else "Авто")
                        click(483)
                        wait(lambda:message(483,0xf0)==1,"Auto on source")
                    snapshot(f"view-{page}-{color}")
                    if page==404:
                        assert ("memory" if en else "памяти") in read(119) and "WAV" in read(120)
                        assert sizing(main,None,0,0,872+fw,636+fh,6)
                        time.sleep(.32)
                        snapshot("dictation-narrow-"+color)
                        assert sizing(main,None,0,0,990+fw,704+fh,6)
                        time.sleep(.32)
                click(305)
                wait(lambda:ready(304) and not ready(400),"compact mode")
                time.sleep(.30)
                assert read(308)==("Speech" if en else "Речь")
                assert read(307)==("Auto" if en else "Авто")
                for choice in (303,302,307):
                    click(choice)
                    wait(lambda:message(choice,0xf0)==1,"speech choice")
                    assert sum(message(i,0xf0) for i in (302,303,307))==1
                    assert read(308)==("Speech" if en else "Речь")
                time.sleep(.25)
                snapshot("compact-"+color)
                reserve=func('RegisterHotKey', W.BOOL, W.HWND, C.c_int, W.UINT, W.UINT)
                release_key=func('UnregisterHotKey', W.BOOL, W.HWND, C.c_int)
                # Reserve a spare function key only inside this disposable runner.
                # No synthetic keyboard input or application focus is required.
                old=message(108,0x147)
                assert old in (0,1,2)
                spare=next((n for n in (1,2,0) if n!=old and reserve(None,762,0x4000,0x77+n)),None)
                assert spare is not None, "Need a free function key for the collision test"
                try:
                    choose(108,spare)
                    wait(lambda: ("Key in use" if en else "Клавиша занята") in read(104), "key conflict")
                    assert read(114)==("Choose an available key" if en else "Выбери свободную клавишу")
                    print("Detected reserved key", read(104), read(114))
                    time.sleep(.18)
                    snapshot("key-conflict-"+color)
                finally:
                    release_key(None,762)
                    choose(108,old)
                wait(lambda: ("Hold " if en else "Удерживай ") in read(114) and
                     ("F"+str(8+old)) in read(114),"restored shortcut")
                assert read(308)==("Speech" if en else "Речь")
                print("Restored available shortcut", read(114))
                click(304)
                wait(lambda:ready(442) and read(455)==source,"project after navigation")
                scrub(64)
            print("Both Windows themes, all five screens and intact project text OK")
        finally:
            if previous is None:
                try:winreg.DeleteValue(prefs,keyname)
                except FileNotFoundError:pass
            else:
                winreg.SetValueEx(prefs,keyname,0,previous[1],previous[0])
            message(0,0x31a)
    message(0,0x111,117,0)
    assert app.wait(timeout=12)==0
    assert project.read_text(encoding='utf8')==text
    assert delta>180
    print('Native Win32 selections, active timestamps, single-track view and resizing OK')
finally:
    if app is not None and app.poll() is None:app.terminate();app.wait(timeout=10)
