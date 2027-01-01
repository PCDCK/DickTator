# Standalone test of a single synthetic render endpoint. No app bundles or streaming service.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -cne 'PCDCK/DickTator' -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:GITHUB_ACTOR -cne 'PCDCK' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/studio-audio-0.5.0-preview.2' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Only for the ephemeral Windows runner in the fork'
}
Set-Location $env:RUNNER_TEMP
New-Item -ItemType Directory -Path render-test | Out-Null
Set-Location render-test
Start-Service AudioEndpointBuilder
Start-Service Audiosrv
$existing = @(Get-PnpDevice -PresentOnly -Class AudioEndpoint -ErrorAction SilentlyContinue)
if ($existing.Count -ne 0) { throw 'Expected an empty audio test VM' }

# Microsoft signed, render-only virtual audio device. Not included in DickTator.
$url = 'https://github.com/Mihonarium/StreamToSpeaker/releases/download/driver-v1.1.1.211/StreamToSpeaker-Driver-1.1.1.211-Signed.zip'
Invoke-WebRequest $url -OutFile .\endpoint.zip
if ((Get-FileHash .\endpoint.zip -Algorithm SHA256).Hash -ne 'e7b8d0f9fdaa2033f8c08ec5bbe7035cfc980a7b59c43122f93b9b3f15828a20') {
    throw 'Endpoint archive changed'
}
Expand-Archive .\endpoint.zip -DestinationPath .\signed
Set-Location .\signed
if (((Get-ChildItem -File | Sort-Object Name).Name -join ',') -ne 'StreamToSpeaker.cat,StreamToSpeaker.inf,StreamToSpeaker.sys') { throw 'Unexpected package' }
$tool = Get-ChildItem -Path 'C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\signtool.exe' | Sort-Object FullName | Select-Object -Last 1
if (!$tool) { throw 'Windows SDK SignTool missing' }
foreach ($file in 'StreamToSpeaker.cat','StreamToSpeaker.sys') {
    $cert = Get-AuthenticodeSignature -FilePath $file
    if ($cert.Status -ne 'Valid' -or $cert.SignerCertificate.Subject -notlike 'CN=Microsoft Windows Hardware Compatibility Publisher,*') {
        throw "Invalid driver signature on $file ($($cert.Status))"
    }
    # The WHQL .sys is dual-signed. Index 1 is Microsoft's production signature.
    if ($file -eq 'StreamToSpeaker.sys') {
        # SignTool does not accept /ds with /kp. Verify the embedded production
        # signature by index and both files under kernel policy using the WHQL catalog below.
        & $tool.FullName verify /pa /ds 1 /v $file
    } else {
        & $tool.FullName verify /kp /v $file
    }
    if ($LASTEXITCODE -ne 0) { throw "Microsoft signature failed on $file" }
}
foreach ($file in 'StreamToSpeaker.inf','StreamToSpeaker.sys') {
    & $tool.FullName verify /kp /c StreamToSpeaker.cat $file
    if ($LASTEXITCODE -ne 0) { throw "Catalog check failed on $file" }
}

# Make just the root node for the signed test device through Windows SetupAPI.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
public static class VirtualOutputCheck {
    [StructLayout(LayoutKind.Sequential)]
    struct Device {public uint cbSize; public Guid ClassGuid; public uint DevInst; public UIntPtr Reserved;}
    [DllImport("setupapi.dll", SetLastError=true)]
    static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid g, IntPtr owner);
    [DllImport("setupapi.dll", SetLastError=true, CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern bool SetupDiCreateDeviceInfoW(IntPtr list,string device,ref Guid g,string description,IntPtr owner,uint flags,ref Device info);
    [DllImport("setupapi.dll", SetLastError=true, CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr list,ref Device info,uint property,byte[] data,uint length);
    [DllImport("setupapi.dll", SetLastError=true)]
    static extern bool SetupDiCallClassInstaller(uint function,IntPtr list,ref Device info);
    [DllImport("setupapi.dll", SetLastError=true)]
    static extern bool SetupDiDestroyDeviceInfoList(IntPtr list);
    static void Check(bool ok) { if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error()); }
    public static void Create() {
        Guid cls = new Guid("4d36e96c-e325-11ce-bfc1-08002be10318");
        IntPtr list = SetupDiCreateDeviceInfoList(ref cls, IntPtr.Zero);
        Check(list != new IntPtr(-1));
        try {
            Device d = new Device{cbSize=(uint)Marshal.SizeOf(typeof(Device))};
            Check(SetupDiCreateDeviceInfoW(list,"MEDIA",ref cls,null,IntPtr.Zero,1,ref d));
            byte[] data = Encoding.Unicode.GetBytes("Root\\StreamToSpeaker\0\0");
            Check(SetupDiSetDeviceRegistryPropertyW(list,ref d,1,data,(uint)data.Length));
            Check(SetupDiCallClassInstaller(0x19,list,ref d));
        } finally { SetupDiDestroyDeviceInfoList(list); }
    }
}
'@
[VirtualOutputCheck]::Create()
pnputil /add-driver .\StreamToSpeaker.inf /install
if ($LASTEXITCODE -ne 0) { throw "Audio fixture setup failed with $LASTEXITCODE" }
for ($n = 0; $n -lt 20; $n++) {
    Start-Sleep -Seconds 1
    $endpoints = @(Get-PnpDevice -PresentOnly -Class AudioEndpoint -ErrorAction SilentlyContinue | Where-Object Status -eq 'OK')
    if ($endpoints.Count -eq 1) { break }
}
Get-PnpDevice -PresentOnly -Class MEDIA -ErrorAction Continue | Select-Object Status,FriendlyName,Problem
if ($endpoints.Count -ne 1) { throw "Expected one render endpoint, found $($endpoints.Count)" }
Write-Host "VM render output $($endpoints[0].FriendlyName)"
