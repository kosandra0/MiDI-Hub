# Builds the public release, copies it to a separate candidate folder and checks it.
# It installs nothing and starts no MIDI Hub window. Run it from your own PowerShell
# window with heavy programs closed:
#   powershell -ExecutionPolicy Bypass -File scripts\build-candidate.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $root

$free = [int]((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB)
"Free memory: $free MB"
if ($free -lt 2000) { throw "Less than 2000 MB free. Close some programs and run this again." }
if (Get-Process cargo, rustc, makensis -ErrorAction SilentlyContinue) { throw "Another build is running. Wait for it to finish." }
$target = Join-Path $root 'target\release\midi-hub.exe'
if (Get-Process midi-hub -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target }) {
  throw "MIDI Hub is running from $target, so the build cannot replace it. Quit it from its tray icon and run this again."
}
$env:CARGO_BUILD_JOBS = '1'
# The build tools report progress on the error stream; only the exit code decides.
$ErrorActionPreference = 'Continue'
npm run tauri build
$ErrorActionPreference = 'Stop'
if ($LASTEXITCODE -ne 0) { throw "The build failed with exit code $LASTEXITCODE." }

$out = 'release\candidates\MIDI-Hub-v1.0.0-engineering-candidate'
New-Item -ItemType Directory -Force $out | Out-Null
$exe = 'target\release\midi-hub.exe'
$setup = 'target\release\bundle\nsis\MIDI Hub_1.0.0_x64-setup.exe'
Copy-Item -LiteralPath $exe, $setup, 'THIRD_PARTY_NOTICES.md' -Destination $out -Force

$problems = @()
foreach ($f in "$out\midi-hub.exe", "$out\MIDI Hub_1.0.0_x64-setup.exe") {
  $bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $f))
  $ascii = [Text.Encoding]::ASCII.GetString($bytes)
  $wide = [Text.Encoding]::Unicode.GetString($bytes)
  foreach ($word in 'teVirtualMIDI', 'virtualMIDICreatePortEx2', 'virtualMIDISendData', 'remote-debugging-port') {
    if ($ascii.Contains($word) -or $wide.Contains($word)) { $problems += "$f contains '$word'" }
  }
  $info = (Get-Item -LiteralPath $f).VersionInfo
  "$f : product '$($info.ProductName)' version $($info.ProductVersion), signature $((Get-AuthenticodeSignature -LiteralPath $f).Status)"
  if ($info.ProductVersion -notlike '1.0.0*') { $problems += "$f has version $($info.ProductVersion)" }
}
$sums = "midi-hub.exe", "MIDI Hub_1.0.0_x64-setup.exe" | ForEach-Object { "$((Get-FileHash -LiteralPath "$out\$_").Hash.ToLower()) *$_" }
$sums | Set-Content -LiteralPath "$out\SHA256SUMS.txt" -Encoding ascii
$sums
if ($problems) { $problems; throw 'The candidate failed its checks.' }
"Candidate ready in $out. Nothing was installed."
