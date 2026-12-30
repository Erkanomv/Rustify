# Builds Rustify and puts it in app\. Everything Cargo downloads stays in this folder, not on C:.
$ErrorActionPreference = 'Stop'
$env:CARGO_HOME = "$PSScriptRoot\.cargo-home"
Push-Location $PSScriptRoot
try {
    cargo build --release
    if ($LASTEXITCODE) { throw 'The build failed.' }
    New-Item -ItemType Directory -Force app | Out-Null
    Copy-Item target\release\rustify.exe app\Rustify.exe -Force
    "Ready: $PSScriptRoot\app\Rustify.exe"
} finally { Pop-Location }
