# Downloads the speech engine's libraries (whisper.cpp) to third_party\engine.
# Every file is checked, so a changed download stops the build.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$version = '1.9.6'
$target = Join-Path $PSScriptRoot '..\third_party\engine'
$packages = @(
    @{ Name = 'whisper.net.runtime.vulkan'; Folder = '';    Hash = 'd2fcb589269d1a70ae164f1402adba977aad3504579dfb50fe993674527be11e' }
    @{ Name = 'whisper.net.runtime';        Folder = 'cpu'; Hash = '7c5b1c3891393123a7e6daa0bb9831d6aeb809e28fceeb917517e2b64ba0ff75' }
)
$speech = @{
    Address = 'https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin'
    Hash    = '2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987'
}

function Save-File([string]$address, [string]$path, [string]$hash) {
    Invoke-WebRequest $address -OutFile $path -UseBasicParsing
    if ((Get-FileHash $path -Algorithm SHA256).Hash -ne $hash) { throw "$address is not the expected file." }
}

New-Item -ItemType Directory -Force "$target\cpu" | Out-Null
foreach ($package in $packages) {
    $archive = Join-Path $target 'package.zip'
    Save-File "https://api.nuget.org/v3-flatcontainer/$($package.Name)/$version/$($package.Name).$version.nupkg" $archive $package.Hash
    $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $archive))
    try {
        foreach ($entry in $zip.Entries | Where-Object FullName -like 'build/win-x64/*.dll') {
            $file = Join-Path (Join-Path (Resolve-Path $target) $package.Folder) $entry.Name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file, $true)
        }
    }
    finally { $zip.Dispose() }
    Remove-Item $archive
}
Save-File $speech.Address (Join-Path $target 'speech.bin') $speech.Hash

# The libraries need Microsoft's C++ runtime, which not every computer has.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$studio = & $vswhere -latest -products * -property installationPath
$runtime = Get-ChildItem "$studio\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" | Sort-Object FullName | Select-Object -Last 1
if (-not $runtime) { throw 'The C++ runtime of Visual Studio Build Tools is missing.' }
foreach ($name in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
    Copy-Item (Join-Path $runtime $name) $target -Force
    Copy-Item (Join-Path $runtime $name) "$target\cpu" -Force
}
Get-ChildItem $target -Recurse -File | Select-Object @{ n = 'File'; e = { $_.FullName.Substring((Resolve-Path $target).Path.Length + 1) } }, Length
