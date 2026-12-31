# Builds the installer (output: dist\ametist-<version>-setup.exe).
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

if (-not (Test-Path 'third_party\engine\whisper.dll')) { & .\tools\get-engine.ps1 }

function Invoke-Checked {
    $program, $arguments = $args
    & $program $arguments
    if ($LASTEXITCODE -ne 0) { throw "$args failed" }
}

# The Opus library is built with CMake, which comes with Visual Studio.
if (-not $env:CMAKE) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $env:CMAKE = & $vswhere -latest -products * -find '**\CMake\bin\cmake.exe' | Select-Object -First 1
}

# Without the remaps the program would contain folder names of this computer.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-feature=+crt-static'
    "--remap-path-prefix=$cargoHome=cargo"
    "--remap-path-prefix=$rustupHome=rustup"
    "--remap-path-prefix=$PSScriptRoot=ametist"
) -join [char]0x1f
# The same for C code; cl.exe reads this variable.
$env:CL = "/d1trimfile:`"$cargoHome\\`""

Invoke-Checked cargo build --release -p ametist-engine
Remove-Item 'target\engine' -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item 'third_party\engine' 'target\engine' -Recurse
Copy-Item 'target\release\engine.exe' 'target\engine'
Invoke-Checked cargo test --release --quiet

Set-Location app
Invoke-Checked npx.cmd --yes '@tauri-apps/cli@2' build
Set-Location ..

foreach ($file in 'target\release\Ametist.exe', 'target\engine\engine.exe') {
    $content = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($file))
    if ($content.Contains($env:USERNAME) -or $content.Contains('Users\')) { throw "$file contains a personal folder name" }
}

# 27.1.0 is called 27.1.
$full = (Select-String '^version = "(.+)"' Cargo.toml).Matches[0].Groups[1].Value
$setup = "dist\ametist-$($full -replace '\.0$', '')-setup.exe"
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item "target\release\bundle\nsis\Ametist_${full}_x64-setup.exe" $setup -Force
Get-Item $setup | Select-Object Name, Length, LastWriteTime
