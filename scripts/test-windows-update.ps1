# Updates an installed Flickline the way the app does: old installer, then the new one with the
# arguments of src-tauri/src/update.rs. Checks that the files are replaced and the app opens.
param([string]$Old, [string]$New, [string]$Version)
$ErrorActionPreference = "Stop"
$dir = "$env:LOCALAPPDATA\Flickline"

Start-Process -Wait $Old -ArgumentList "/S"
$before = (Get-Item "$dir\flickline.exe").VersionInfo.ProductVersion
Write-Host "installed: $before"
if ($before -eq $Version) { throw "the old installer is already $Version" }

# A library that the new FFmpeg no longer has, a cache of the user, and an ffmpeg.exe that is
# still closing.
Set-Content "$dir\ffmpeg\old-codec.dll" "old"
New-Item -ItemType Directory -Force "$dir\cache" | Out-Null
Set-Content "$dir\cache\keep.txt" "user"
$busy = Start-Process -PassThru -WindowStyle Hidden "$dir\ffmpeg\ffmpeg.exe" `
  -ArgumentList "-loglevel error -re -f lavfi -i anullsrc -t 4 -f null -"

$setup = Start-Process -PassThru $New -ArgumentList "/P", "/UPDATE", "/R"
if (-not $setup.WaitForExit(120000)) { throw "the installer is still waiting (for an answer?)" }
if ($setup.ExitCode -ne 0) { throw "the installer ended with $($setup.ExitCode)" }
if (-not $busy.HasExited) { throw "did not wait for ffmpeg.exe" }

$after = (Get-Item "$dir\flickline.exe").VersionInfo.ProductVersion
if ($after -ne $Version) { throw "still $after" }
if (Test-Path "$dir\ffmpeg\old-codec.dll") { throw "old files are left" }
if (-not (Test-Path "$dir\ffmpeg\ffmpeg.exe")) { throw "ffmpeg.exe is missing" }
if (-not (Test-Path "$dir\cache\keep.txt")) { throw "the cache of the user is gone" }

$app = $null
foreach ($i in 1..20) {
  $app = Get-Process flickline -ErrorAction SilentlyContinue
  if ($app) { break }
  Start-Sleep 1
}
if (-not $app) { throw "the app was not opened again" }
Write-Host "ok: $before -> $after, and it is open"
$app | Stop-Process -Force
