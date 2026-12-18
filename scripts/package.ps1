#requires -Version 7.4
<#
.SYNOPSIS
Builds everything that a release contains, in the folder dist.

.DESCRIPTION
Needs Rust and cargo-about. Inno Setup is unpacked in target\tools, without installing it.
#>

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$version = (cargo pkgid --package cap) -replace '.*[#@]'
$dist = 'dist'
Remove-Item $dist -Recurse -Force -ErrorAction Ignore
New-Item $dist -ItemType Directory | Out-Null

cargo build --release --locked --package cap
# Some licence texts are downloaded. After a failed download, the list has a template in their place.
foreach ($attempt in 1..3) {
    cargo about generate --locked --fail --manifest-path crates/cap/Cargo.toml --config about.toml `
        --output-file THIRD-PARTY-NOTICES.html about.hbs
    $isComplete = -not (Select-String -Path THIRD-PARTY-NOTICES.html -Pattern '&lt;year&gt;' -SimpleMatch -Quiet)
    if ($isComplete) { break }
    Start-Sleep -Seconds (5 * $attempt)
}
if (-not $isComplete) {
    throw 'THIRD-PARTY-NOTICES.html misses the name of a copyright holder. Check the network, or add the package to about.toml.'
}

# The program has to run on a computer without the Visual C++ runtime.
$exe = 'target\release\cap-snip.exe'
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Convert-Path $exe)))
if ($text -match '(?i)(vcruntime|msvcp)\d+\.dll') { throw "$exe needs $($Matches[0])" }

$icon = Get-ChildItem 'target\release\build\cap-*\out\cap.ico' | Sort-Object LastWriteTime | Select-Object -Last 1
Copy-Item $icon 'target\release\cap.ico'

$inno = 'target\tools\inno-setup-7.1.1'
if (-not (Test-Path "$inno\ISCC.exe")) {
    $setup = 'target\tools\innosetup-7.1.1-x64.exe'
    New-Item (Split-Path $setup) -ItemType Directory -Force | Out-Null
    Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' -OutFile $setup
    $expected = '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0'
    if ((Get-FileHash $setup).Hash -ne $expected) { throw 'The download of Inno Setup is not the expected file.' }
    $arguments = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /CURRENTUSER /PORTABLE=1 /DIR="{0}"' -f (Join-Path $PWD $inno)
    $process = Start-Process $setup $arguments -Wait -PassThru
    if ($process.ExitCode) { throw "Inno Setup stopped with code $($process.ExitCode)." }
}
& "$inno\ISCC.exe" /Qp "/DAppVersion=$version" installer\cap.iss

$portable = 'target\portable\Cap Screenshot'
Remove-Item $portable -Recurse -Force -ErrorAction Ignore
New-Item $portable -ItemType Directory | Out-Null
Copy-Item $exe, THIRD-PARTY-NOTICES.html $portable
Copy-Item LICENSE "$portable\LICENSE.txt"
Compress-Archive $portable "$dist\Cap-$version-portable-x64.zip"
# Turns the addresses in a crash report into places in the source, for example with llvm-symbolizer.
Compress-Archive 'target\release\cap_snip.pdb' "$dist\Cap-$version-symbols-x64.zip"

$sums = Get-ChildItem $dist | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_).Hash.ToLower(), $_.Name }
# sha256sum does not accept Windows line endings.
Set-Content "$dist\SHA256SUMS.txt" (($sums -join "`n") + "`n") -NoNewline
Get-ChildItem $dist | Format-Table Name, Length
