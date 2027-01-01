$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:GITHUB_REPOSITORY -ne 'PCDCK/DickTator') { throw 'Disposable test runner only' }
$dir = Join-Path $env:RUNNER_TEMP ('Preview ' + [char]0x042F + ' test')
Expand-Archive -Path (Join-Path $PWD 'dist\DickTator-windows-x64.zip') -DestinationPath $dir
$app = Join-Path $dir 'DickTator.exe'
function SelfTest([int] $Expected) {
    $test = Start-Process $app -ArgumentList '--self-test' -PassThru -Wait
    if ($test.ExitCode -ne $Expected) { throw "Unexpected self-test exit code $($test.ExitCode)" }
}
SelfTest 0
$file = Join-Path $dir 'Translations\vocab.ruen.spm.zst'
$before = [IO.File]::ReadAllBytes($file)
Move-Item -LiteralPath $file -Destination "$file.orig"
SelfTest 1
[IO.File]::WriteAllBytes($file, $before[0..2047])
SelfTest 1
Copy-Item -LiteralPath "$file.orig" -Destination $file -Force
Remove-Item -LiteralPath "$file.orig"
SelfTest 0
Write-Host 'Missing and incomplete language assets detected. Restored package OK.'
$sample = Join-Path $dir 'Voice test.wav'
$speech = $false
try {
    Add-Type -AssemblyName System.Speech
    $tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
    try {
        $voice = @($tts.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq 'en' })[0]
        if ($null -ne $voice) {
            $tts.SelectVoice($voice.VoiceInfo.Name)
            $tts.SetOutputToWaveFile($sample)
            $tts.Speak('Hello, how are you? The weather is nice today. This is a test of local voice recognition.')
            $tts.SetOutputToNull()
            $speech = $true
        }
    } finally { $tts.Dispose() }
} catch { Write-Host 'Speech synthesizer unavailable in this Windows image.' }
if (!$speech) {
    Write-Host 'No English SAPI voice. Checking silent PCM import instead.'
    python -c "import wave,sys; f=wave.open(sys.argv[1],'wb'); f.setparams((1,2,16000,0,'NONE','NONE')); f.writeframes(bytes(160000)); f.close()" $sample
    if ($LASTEXITCODE -ne 0) { throw 'Cannot create silent sample' }
} else { Write-Host 'English SAPI fixture synthesized on this VM' }
$original = (Get-FileHash -Algorithm SHA256 -LiteralPath $sample).Hash
Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class PreviewUI {
    delegate bool EnumFn(IntPtr window, IntPtr state);
    [DllImport("user32")] static extern bool EnumWindows(EnumFn cb, IntPtr state);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32")] static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32", CharSet=CharSet.Unicode, ExactSpelling=true)] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, StringBuilder text, uint flags, uint timeout, out IntPtr result);
    static IntPtr main;
    static int pid;
    static bool Owned(IntPtr h) {
        uint owner;
        return h!=IntPtr.Zero && GetWindowThreadProcessId(h, out owner)!=0 && owner == pid;
    }
    static IntPtr Child(int id) {
        var item=GetDlgItem(main, id);
        if (!Owned(item)) throw new Exception("Cannot find app control " + id);
        return item;
    }
    static void Wait(string name, Func<bool> found) {
        var t=Stopwatch.StartNew();
        while (!found()) {
            if (t.ElapsedMilliseconds > 30000) throw new Exception("Timeout waiting for " + name);
            Thread.Sleep(50);
        }
    }
    static string Read(int id) {
        if ((id == 443 || id == 460) && GetDlgItem(main,id)==IntPtr.Zero) return "";
        IntPtr result;
        var value=new StringBuilder(4096);
        if (SendMessageTimeoutW(Child(id), 13, (IntPtr)4096, value, 2, 5000, out result) == IntPtr.Zero)
            throw new Exception("Unresponsive text " + id);
        return value.ToString();
    }
    static bool Enabled(int id) { if (GetDlgItem(main,id)==IntPtr.Zero) return false; var h=Child(id); return IsWindowEnabled(h) && IsWindowVisible(h); }
    static void Click(int id) {
        Wait("button " + id, ()=>Enabled(id));
        IntPtr result;
        if (SendMessageTimeoutW(Child(id), 245, IntPtr.Zero, null, 2, 5000, out result) == IntPtr.Zero)
            throw new Exception("Unresponsive control " + id);
    }
    public static void Run(int launched, bool speech) {
        pid = launched;
        main = IntPtr.Zero;
        Wait("main window", ()=>{
            EnumWindows((h,s)=>{
                if (Owned(h) && IsWindowVisible(h) && GetDlgItem(h,410)!=IntPtr.Zero) {
                    main=h;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return main!=IntPtr.Zero;
        });
        Wait("the requested file", ()=>Read(460).Contains("Voice test.wav"));
        Click(486);
        Click(464);
        Wait("finished file", ()=> Read(443).Length>0 && Enabled(441) && Enabled(464));
        string transcript=Read(455);
        Console.WriteLine("File status " + Read(443) + " " + Read(456));
        Console.WriteLine(transcript);
        string lower=transcript.ToLowerInvariant();
        if (speech) {
            if (!lower.Contains("hello") && !lower.Contains("weather") && !lower.Contains("test"))
                throw new Exception("English speech missing from transcript");
            if (!transcript.Contains("EN")) throw new Exception("No detected language");
            bool ru=false;
            foreach(char c in transcript) if(c>='\u0410' && c<='\u044f') ru=true;
            if(!ru) throw new Exception("Russian translation missing");
            Console.WriteLine("Native Windows speech recognition with translation OK");
        } else if (transcript.Trim().Length != 0) {
            throw new Exception("Unexpected text in silent file");
        }
        IntPtr result;
        if (SendMessageTimeoutW(main, 0x111, (IntPtr)117, null, 2, 5000, out result) == IntPtr.Zero)
            throw new Exception("Exit request failed");
    }
}
'@
$instance = Start-Process $app -ArgumentList ('"' + $sample + '"') -PassThru
try {
    [PreviewUI]::Run($instance.Id,$speech)
    if (!$instance.WaitForExit(12000) -or $instance.ExitCode -ne 0) { throw 'App did not exit cleanly' }
} finally {
    if (!$instance.HasExited) { $instance.Kill() }
}
if ($original -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $sample).Hash) { throw 'Source file changed' }
Write-Host 'Packaged file processing, original hash and clean exit OK.'
