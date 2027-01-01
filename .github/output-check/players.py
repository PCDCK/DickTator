"""Bilingual two-player verification for the portable Windows build. Hosted VM only."""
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
    limit=time.monotonic()+150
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
    while time.monotonic()<limit and not (temp/'done').exists() and not (temp/f"finish-{lane}").exists():time.sleep(.10)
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
def measure(path,own,other,mix=False):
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
        assert a>10 and sum(x[0]>10 for x in tones)>=6
        if mix: assert b>10 and sum(x[1]>10 for x in tones)>=6
        else: assert a>10*b
    return count

import struct,zlib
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
def snapshot(label,panel=None,confirm=None):
    h=control(0) if panel is None else panel
    assert owned(h)
    b=W.RECT()
    assert rect(h,C.byref(b))
    width,height=b.right,b.bottom
    assert 395<=width<=2400 and (380 if panel is None else 100)<=height<=1680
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
    # Dedicated hosted client with just the two selected test programmes.
    # Capture the real dark timer strip and source controls only.
    stride=4*width
    if panel is None:
        assert width==990 and height>=636,(width,height)
        x0,y0=216,72
        width,height=760,258
    else:
        assert (width,height)==(770,146),(width,height)
        x0=y0=0
    rows=bytearray()
    for i in range(y0,y0+height):
        rgb=bytearray(width*3)
        src=data[i*stride+4*x0:i*stride+4*(x0+width)]
        for c in range(3):rgb[c::3]=src[2-c::4]
        rows.extend(b'\0');rows.extend(rgb)
    result=b'\x89PNG\r\n\x1a\n'+png(b'IHDR',struct.pack('>IIBBBBB',width,height,8,2,0,0,0))+png(b'IDAT',zlib.compress(rows,3))+png(b'IEND',b'')
    if confirm is not None and not confirm():return False
    assert len(result)>3200
    Path('meters',label+'.png').write_bytes(result)
    if not label.startswith("frame-"):print(label,width,height,len(result))
    return True



def overlay():
    found=[]
    @Enum
    def visit(h,l):
        if owned(h) and visible(h) and child(h,501):
            found.append(h)
        return True
    enum(visit,0)
    return next(iter(found),None)

def caption(h,index):
    item=child(h,index)
    assert owned(item)
    if not visible(item):return ""
    buf=C.create_unicode_buffer(600)
    result=C.c_ssize_t()
    assert send(item,13,len(buf),C.addressof(buf),2,2500,C.byref(result))
    return buf.value

sampled_pairs={}
def caption_checks(h,stamp,seen):
    def columns():return [tuple(caption(h,i+j) for j in range(3)) for i in [600,603]]
    cols=columns()
    if not all(a and b and c for a,b,c in cols):
        return
    # Geometry, visibility and the bitmap belong to the same rendering.
    # If a new utterance arrived in between, sample the next frame.
    single=any(caption(h,k) for k in (501,502))
    bounds=[]
    for i in range(600,606):
        area=W.RECT()
        assert wr(child(h,i),C.byref(area))
        bounds.append((area.left,area.top,area.right,area.bottom))
    if cols!=columns():return
    assert not single
    for i,(name,source,trans) in enumerate(cols):
        assert name.startswith(str(i+1)+" · "),name
    for i,(l,t,r,b) in enumerate(bounds):
        assert l<r and t<b and all(r<=x or l>=right or b<=y or t>=bottom for x,y,right,bottom in bounds[:i]), (l,t,r,b,bounds)
    def language(text):
        en=sum(c.isascii() and c.isalpha() for c in text)
        ru=sum('а'<=c.lower()<='я' or c in 'Ёё' for c in text)
        if min(len(text),max(en,ru))<5:return '-'
        return 'en' if en>ru else 'ru'
    codes=[(language(b),language(c)) for a,b,c in cols]
    if codes==[('en','ru'),('ru','en')]:key='first'
    elif codes==[('ru','en'),('en','ru')]:key='second'
    else:return
    # Keep the progression of real drafts and settled pairs. The longest
    # draft is often a partial sentence and does not represent the final text.
    if sampled_pairs.get(key)!=cols:
        if snapshot("sample-%s-%05d"%(key,round(stamp*1000)),h,lambda:cols==columns()):
            sampled_pairs[key]=cols
    spaces=sum(len(b)+len(c) for a,b,c in cols)
    if spaces>seen.get(key,0) and snapshot("paired-"+key,h,lambda:cols==columns()):
        seen[key]=spaces
        print("Independent floating captions",key,codes,"at",round(stamp,2),spaces)

def check_spoken_turns():
    Path('meters').mkdir(exist_ok=True)
    heard=[[],[]]
    start=time.monotonic()
    stamps=[]
    first=last=False
    seen={}
    panel=wait(overlay,"floating captions panel")
    while True:
        names=[read(470+lane).split()[0] for lane in range(2)]
        for lane,lang in enumerate(names):
            if lang in ("RU","EN") and (not heard[lane] or lang!=heard[lane][-1]):
                heard[lane].append(lang)
                print("Live language",lane+1,lang,"at",round(time.monotonic()-start,2))
        stamp=time.monotonic()-start
        frame="frame-%04d"%len(stamps)
        snapshot(frame)
        if len(stamps)%2==0:caption_checks(panel,stamp,seen)
        stamps.append({"file":frame+".png","at":stamp})
        if names==["EN","RU"] and not first:
            snapshot("bilingual-before")
            first=True
        elif names==["RU","EN"] and not last:
            snapshot("bilingual-after")
            last=True
        if all((temp/f"played-{i}").exists() for i in range(2)):break
        if time.monotonic()-start>40:raise TimeoutError("both players")
        assert app.poll() is None and all(p.poll() is None for p in players)
        time.sleep(max(.008,.105-(time.monotonic()-start-stamp)))
    Path("meters/stamps.json").write_text(json.dumps(stamps),encoding="utf8")
    print("Recorded mixer controls",len(stamps),round(stamps[-1]['at'],2))
    print("Live language sequences",heard,"first and second language pairs",first,last)
    assert all(heard[i] and heard[i][0]==expected[0] and heard[i][-1]==expected[-1]
               for i,expected in enumerate([["EN","RU"],["RU","EN"]])),heard
    assert first and last
    assert seen, "No simultaneous original and translation pairs in captions"
    for _ in range(11):
        time.sleep(.08)
        caption_checks(panel,time.monotonic()-start,seen)
    assert set(sampled_pairs)=={"first","second"}, "Both translation directions must appear on both sides"
    print("Bilingual caption pairs observed in both directions")

from bilingual import prepare, verify
refs = prepare(temp)
# The hosted VM starts with animations disabled. Test the ordinary animated
# path as well, using only a temporary setting on this disposable VM.
spi=func('SystemParametersInfoW',W.BOOL,W.UINT,W.UINT,C.c_void_p,W.UINT)
def animations():
    state=W.BOOL()
    assert spi(0x1042,0,C.byref(state),0)
    return int(bool(state.value))
prior=animations()
try:
    if not prior:
        assert spi(0x1043,0,1,0)
    print("Hosted render path. Animated meters enabled",animations(),"previous",prior)
    for i in range(2):
        assert (temp/f"speech-{i}.wav").stat().st_size>20000
        players.append(subprocess.Popen([sys.executable,__file__,"tone",str(i)]))
    wait(lambda:all((temp/f"ready-{i}").exists() for i in range(2)),"players")
    app=subprocess.Popen([str(Path("dist/preview/DickTator.exe").absolute())])
    main=wait(find,'compact dictation')
    wait(lambda:ready(304) and ready(307), 'Compact speech selector')
    assert not visible(control(400)) and message(307,240)==1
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
        wait(lambda:ready(484+lane) and message(ctl,0x147)==index,"source selected")
        click(484+lane)
        wait(lambda:message(484+lane,240)==1,"Auto selected")
        print(f"Player: {read(ctl)} · {freq[lane]} Hz")
    assert message(423,0x147)==0 and read(436)=="Вкл.",(read(423),read(436))
    for lane,p in enumerate(players):
        ctl=424+lane
        assert message(ctl,0x147)==app_choice(ctl,p.pid)
    # A running process may be on exactly one lane. Move it twice and
    # confirm language and mute belong to the process on both passes.
    def ordered(a, b):
        return all(
            read(control_id).endswith(" · " + str(players[own].pid))
            and app_choice(control_id,players[other].pid) is None
            for control_id,own,other in [(424,a,b),(425,b,a)]
        )
    wait(lambda: ordered(0,1), "distinct source menus")
    click(432)
    click(435)
    click(473)
    wait(lambda: message(432,240)==1 and message(435,240)==1 and read(473)=="Включить", "before swapping")
    click(422)
    wait(lambda: ordered(1,0) and message(433,240)==1 and message(434,240)==1
         and read(473)=="Заглушить" and read(474)=="Включить", "source language and mute after swap")
    click(422)
    wait(lambda: ordered(0,1) and message(432,240)==1 and message(435,240)==1
         and read(473)=="Включить" and read(474)=="Заглушить","restored source order")
    click(473)
    click(484)
    click(485)
    wait(lambda: read(473)=="Заглушить" and message(484,240)==1 and message(485,240)==1, "both players Auto")
    print("Duplicate prevention, source swap with language and mute, restore and Auto OK")
    if message(440,240)!=1:
        click(440)
    wait(lambda:message(440,240)==1,"floating captions selected")
    before_start=time.monotonic()
    click(416)
    wait(lambda:ready(417),"recording active")
    running_at=time.monotonic()
    time.sleep(2.35)
    print("Recorded",read(413),read(414),read(456))
    # Lane zero is off. Silence just the first selected process. Keep
    # measuring the other one, then pause and resume the whole group.
    click(473)
    wait(lambda:read(473)=="Включить","first lane muted")
    time.sleep(1.45)
    click(473)
    wait(lambda:read(473)=="Заглушить","first lane unmuted")
    time.sleep(.95)
    click(417)
    wait(lambda:read(417)=="Продолжить","global pause")
    pause_start=time.monotonic()
    paused=read(414)
    panel=wait(overlay,"caption panel on pause")
    wait(lambda:caption(panel,501)=="Пауза" and not any(caption(panel,i) for i in range(600,609)),"paused caption is clear")
    time.sleep(2.05)
    assert read(414)==paused,(paused,read(414))
    click(417)
    wait(lambda:read(417)=="Пауза","global resume")
    pause_seconds=time.monotonic()-pause_start
    time.sleep(1.25)
    (temp/"speak").touch()
    check_spoken_turns()
    time.sleep(.6)
    stopping_at=time.monotonic()
    click(416)
    wait(lambda:ready(416) and ready(421) and read(416)=="Записать","recording stopped")
    wait(lambda:not overlay(), "caption panel dismissed")
    if message(440,240)==1:
        click(440)
    wait(lambda:message(440,240)==0,"restore captions preference")
    print("Final recording state",read(413),read(414),read(456))
    print("Transcript visible", bool(read(455)))
    print("Recorded",read(413),read(414))
    first,=root.glob("*/session.dicktator")
    phase=json.loads(first.read_text(encoding="utf8"))
    ms=phase["duration_ms"]
    # Start-up of the audio devices is asynchronous. Bracket the actual
    # recording interval by the two observable UI transitions.
    shortest=round(1000*(stopping_at-running_at-pause_seconds))-450
    longest=round(1000*(stopping_at-before_start-pause_seconds))+450
    print("Pause duration excluded", round(pause_seconds,3), "s · expected",shortest,longest,"ms · measured",ms,"ms")
    assert shortest<=ms<=longest
    levels=[]
    for i in (1,2):
        with wave.open(str(first.parent/f"track-0{i}.wav"),"rb") as f:
            assert f.getnchannels()==2 and f.getsampwidth()==2 and f.getframerate()==48000
            assert abs(f.getnframes()/48-ms)<3
            raw=array.array("h", f.readframes(48000*5))
        levels.append([max(map(abs,raw[j:j+9600])) for j in range(0,len(raw),9600)])
    assert len(levels[0])==len(levels[1])==50
    silent=[i for i,(a,b) in enumerate(zip(*levels)) if a==0 and b>20]
    longest_run=max((next((k for k in range(1,len(silent)+1) if i+k not in silent),0) for i in silent),default=0)
    print("Selective mute in WAV · consecutive silent 100 ms windows, second source still active",longest_run)
    assert longest_run>=9
    assert all(max(l[2:13])>20 and max(l[41:])>20 for l in levels)
    iconic=func("IsIconic",W.BOOL,W.HWND)
    def hidden():
        return not visible(main) or bool(iconic(main))
    def restore():
        # Use the tray's own Show command, addressing only the app this test launched.
        message(0,0x111,301)
        wait(lambda: not hidden() and visible(control(400)),"same Studio window restored")
    def record_once(count):
        click(416)
        wait(lambda:ready(417),"record additional")
        begun=time.monotonic()
        if count==2:
            message(0,0x10)  # close to the notification area
        else:
            message(0,0x112,0xF020)  # SC_MINIMIZE
        wait(hidden,"close/minimize while capturing")
        time.sleep(1.75 if count==2 else 9.2)
        assert app.poll() is None and hidden()
        if count==2:
            # Pause while hidden, reopen and resume using the tray actions.
            message(0,0x111,481)
            restore()
            wait(lambda:ready(417) and read(417)=="Продолжить","tray pause")
            paused_at=time.monotonic()
            previous=read(414)
            time.sleep(1.45)
            assert previous==read(414)
            message(0,0x10)
            wait(hidden,"hide while paused")
            message(0,0x111,481)
            restore()
            wait(lambda:ready(417) and read(417)=="Пауза","tray resume")
            paused=time.monotonic()-paused_at
            time.sleep(1.15)
            stopped=time.monotonic()
            click(416)
        else:
            paused=0
            stopped=time.monotonic()
            message(0,0x111,480)
            time.sleep(.35)
            assert hidden() and app.poll() is None
            restore()
        wait(lambda:ready(416) and ready(421) and read(416)=="Записать","stopped additional")
        items=sorted(root.glob("*/session.dicktator"))
        assert len(items)==count
        duration=json.loads(items[-1].read_text(encoding="utf8"))["duration_ms"]
        print("Recording via notification actions",count,duration,"ms · pause/resume" if count==2 else "ms · minimized past idle release and stopped")
        assert abs(duration-1000*(stopped-begun-paused))<1000
        with wave.open(str(items[-1].parent/"track-01.wav"),"rb") as signal:
            assert abs(signal.getnframes()/signal.getframerate()*1000-duration)<3
            signal.setpos(int((duration/1000-.6)*signal.getframerate()))
            assert max(map(abs,array.array("h",signal.readframes(18000))))>100
        return items[-1]
    # Both test players continue rendering. Select only the second player.
    click(438)
    choose(424,app_choice(424,players[1].pid))
    single=record_once(2)
    data=json.loads(single.read_text(encoding="utf8"))
    assert len(data["tracks"])==1 and data["tracks"][0]["name"].endswith(" · "+str(players[1].pid))
    measure(single.parent/"track-01.wav",freq[1],freq[0])
    print("Isolated one process while a second player was active")
    # Explicitly select the full synthetic output. Both tones should now appear.
    choose(424,message(424,0x146)-1)
    assert read(424)=="Весь звук Windows",read(424)
    mixed=record_once(3)
    data=json.loads(mixed.read_text(encoding="utf8"))
    assert len(data["tracks"])==1
    measure(mixed.parent/"track-01.wav",freq[0],freq[1],mix=True)
    print("Output captured both processes after explicitly selecting system mix")
    # Lose a selected process. Do not fall back to the other process or to the mix.
    choose(424,app_choice(424,players[0].pid))
    click(416)
    wait(lambda:ready(417),"active at source loss")
    time.sleep(2.5)
    (temp/"finish-0").touch()
    ended.add(players[0].pid)
    assert players[0].wait(timeout=5)==0
    wait(lambda:ready(421) and ready(416) and read(416)=="Записать","stopped after loss",10)
    print("Final source loss status",read(413),read(414),read(456))
    assert "Источник звука отключён" in read(456)
    items=sorted(root.glob("*/session.dicktator"))
    assert len(items)==4
    lost=items[-1]
    lost_state=json.loads(lost.read_text(encoding="utf8"))
    assert len(lost_state['tracks'])==1 and 2000<=lost_state["duration_ms"]<=4500
    measure(lost.parent/"track-01.wav",freq[0],freq[1])
    print("Isolated selection stopped on exit of its owner and preserved its WAV")
    message(0,0x111,117,0)
    assert app.wait(timeout=15)==0
    (temp/"done").touch()
    for p in players:assert p.wait(timeout=5)==0
    project=first
    state=json.loads(project.read_text(encoding="utf8"))
    assert state["version"]==2 and len(state["tracks"])==2
    counts=[measure(project.parent/f"track-0{i+1}.wav",freq[i],freq[1-i]) for i in range(2)]
    assert counts[0]==counts[1]
    print("Isolated two simultaneous process signals in both channels of both WAV files")
    # Match only the known SAPI test tokens. Never print untrusted audio content.
    script = [s.split() for s in (
        'hello how are you the weather is nice today this is a test of local voice recognition',
        'please send me a message i will travel to london by train tomorrow thank you for your help')]
    for lane in range(2):
        for c in state['cues']:
            if c['track'] != lane:
                continue
            text = c['original'].lower()
            words = text.split()
            # Report numeric boundaries, lengths and match counts, never the source text.
            print("Cue", lane, c["language"], c["start"], c["end"],
                  "words", len(words), "latin", sum("a"<=x<="z" for x in text),
                  "cyrillic", sum("а"<=x<="я" for x in text), "ru_ref", len(set(words).intersection(refs[lane])),
                  "sapi", [script[lane].index(x) if x in script[lane] else -1
                           for x in (w.strip('".,!?') for w in words)])
    for i in range(2):
        track=state["tracks"][i]
        assert track["name"].endswith(" · "+str(players[i].pid)) and track["language"]=="auto",track
        cues=[c for c in state['cues'] if c['track']==i]
        verify(cues, i, refs)
    for lang in ("ru", "en"):
        for ext in ("txt", "srt", "vtt"):
            output = project.parent / f"{lang}.{ext}"
            text = output.read_text(encoding="utf-8-sig")
            for cue in state["cues"]:
                phrase = cue["original"] if cue["language"] == lang else cue["translated"]
                assert phrase.strip() and " ".join(phrase.split()) in " ".join(text.split()), (lang, ext)
    print("Both monolingual transcript and subtitle exports verified")
    print("Isolated the two speakers and translated their speech in the unmodified Windows ZIP")
finally:
    if not prior:
        assert spi(0x1043,0,0,0) and animations()==prior
    (temp/"done").touch()
    for p in players+[app]:
        if p and p.poll() is None:
            p.terminate()
            p.wait(timeout=5)
