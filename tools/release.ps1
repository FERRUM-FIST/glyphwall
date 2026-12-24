# Builds the downloads for the current version: the installer, the zip and latest.txt, the three files to
# attach to a GitHub release tagged v<version>. Installed copies compare latest.txt with their own version
# and update from the zip.
#   powershell -File tools\release.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
# A commit kept private must not end up in a download by being checked out at the wrong moment.
if ((git log -20 --format=%s) -match 'do not push') { throw 'this checkout holds a commit marked "do not push"; package from main' }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'no version in Cargo.toml' }
$name = "GlyphWall-$version-windows-x64"

# No runtime to install, and no folder or user name of this computer inside the programs.
$env:CARGO_TARGET_DIR = Join-Path $root 'target\dist-build'
# Separated by the unit separator, since folder names may hold spaces.
$flags = '-C', 'target-feature=+crt-static', "--remap-path-prefix=$HOME=home", "--remap-path-prefix=$root=glyphwall"
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
cargo build --release --locked
if ($LASTEXITCODE) { throw 'the build failed' }

$dist = Join-Path $root 'target\dist'
$folder = Join-Path $dist $name
Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $folder | Out-Null
foreach ($exe in 'glyphwall', 'glyphwalld', 'glyphwall-ui', 'glyphwall-player') {
    Copy-Item "$env:CARGO_TARGET_DIR\release\$exe.exe" $folder
}
Copy-Item LICENSE $folder
# Its presence is what lets a copy update itself.
Set-Content "$folder\release.txt" $version
Set-Content "$folder\START HERE.txt" @"
GlyphWall $version for Windows 11 (64-bit)

1. Unzip this folder somewhere you will keep it.
2. Run glyphwalld.exe. GlyphWall appears in the tray, next to the clock.
3. Open its window from the tray icon, or run glyphwall-ui.exe.

The programs are not code-signed, so Windows SmartScreen may warn you.
Choose "More info", then "Run anyway".

It looks for a newer release on GitHub once a day and installs it. To stop
that, untick "Update automatically" in the tray menu.

To remove it: turn off start with Windows in the tray, quit GlyphWall,
then delete this folder and %LOCALAPPDATA%\GlyphWall.

Source: https://github.com/FERRUM-FIST/glyphwall
"@

$zip = Join-Path $dist "$name.zip"
Compress-Archive -Path $folder -DestinationPath $zip -Force
$sum = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Set-Content "$dist\latest.txt" $version, $sum

# The installer carries that very package inside it.
$env:GLYPHWALL_PAYLOAD = $zip
cargo build --release --locked -p glyphwall-setup
if ($LASTEXITCODE) { throw 'the installer did not build' }
$env:GLYPHWALL_PAYLOAD = $null
$setup = Join-Path $dist "GlyphWall-Setup-$version.exe"
Copy-Item "$env:CARGO_TARGET_DIR\release\glyphwall-setup.exe" $setup -Force
Write-Host "Attach to the release v${version}:`n  $setup`n  $zip`n  $dist\latest.txt"
