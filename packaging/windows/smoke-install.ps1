<#
.SYNOPSIS
  Install, launch and uninstall the Windows setup on a real Windows machine.

.DESCRIPTION
  A cross-build from Linux proves the code compiles and the installer packs; it proves nothing
  about Windows. This script closes the gap by doing what a user does:

    1. install the NSIS setup silently into a scratch directory,
    2. check the app, the uninstaller and the unpacked engine tree are on disk,
    3. run a bundled engine and read its version (a file on disk is not a working engine),
    4. start the app and wait for its first window,
    5. uninstall silently and check nothing is left behind.

  Any failure exits non-zero with a "FAIL:" line, so CI can gate on it.

.PARAMETER Setup
  Path to the *-setup.exe built by `npx tauri build --bundles nsis`.

.PARAMETER InstallDir
  Scratch install directory. It must not contain spaces: NSIS only accepts an unquoted /D
  and would otherwise install into a path with the quotes as literal characters.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$Setup,
  [string]$InstallDir = (Join-Path ([IO.Path]::GetTempPath()) 'zeidex-smoke')
)

$ErrorActionPreference = 'Stop'

function Fail([string]$Message) {
  Write-Host "FAIL: $Message" -ForegroundColor Red
  exit 1
}

function Pass([string]$Message) {
  Write-Host "ok: $Message" -ForegroundColor Green
}

function Wait-Gone([string]$Path, [int]$Seconds) {
  $deadline = (Get-Date).AddSeconds($Seconds)
  while ((Test-Path -LiteralPath $Path) -and ((Get-Date) -lt $deadline)) {
    Start-Sleep -Milliseconds 500
  }
}

if (-not (Test-Path -LiteralPath $Setup)) { Fail "setup not found: $Setup" }
if ($InstallDir -match '\s') {
  Fail "InstallDir must not contain spaces (NSIS /D cannot be quoted): $InstallDir"
}
$setupPath = (Resolve-Path -LiteralPath $Setup).Path

if (Test-Path -LiteralPath $InstallDir) {
  Remove-Item -LiteralPath $InstallDir -Recurse -Force
}

Write-Host "installing $setupPath -> $InstallDir"
$install = Start-Process -FilePath $setupPath -ArgumentList '/S', "/D=$InstallDir" -Wait -PassThru
if ($install.ExitCode -ne 0) { Fail "installer exited $($install.ExitCode)" }
Pass 'installer finished'

$exe = Join-Path $InstallDir 'zeidex-app.exe'
$uninstaller = Join-Path $InstallDir 'uninstall.exe'
if (-not (Test-Path -LiteralPath $exe)) { Fail "missing after install: $exe" }
if (-not (Test-Path -LiteralPath $uninstaller)) { Fail "missing after install: $uninstaller" }
Pass 'application and uninstaller present'

# The install hook unpacks engines.7z and deletes it; finding it still there means the hook
# did not run and the app would report every engine as missing.
if (Test-Path -LiteralPath (Join-Path $InstallDir 'engines\engines.7z')) {
  Fail 'engines.7z was not unpacked by the install hook'
}
$ffmpeg = Join-Path $InstallDir 'engines\ffmpeg.exe'
if (-not (Test-Path -LiteralPath $ffmpeg)) { Fail "bundled ffmpeg missing after install: $ffmpeg" }

# Collect the output before taking the first line: `Select-Object -First 1` in the middle of a
# pipeline stops the native process early, so $LASTEXITCODE would read a broken pipe, not ffmpeg.
$versionOut = & $ffmpeg -version 2>&1
$versionCode = $LASTEXITCODE
if ($versionCode -ne 0) { Fail "bundled ffmpeg exited $versionCode" }
$version = ($versionOut | Select-Object -First 1)
if ("$version" -notmatch 'ffmpeg version') { Fail "bundled ffmpeg did not print a version: $version" }
Pass "bundled engine runs: $version"

Write-Host 'launching the app'
$app = Start-Process -FilePath $exe -PassThru
$deadline = (Get-Date).AddSeconds(45)
$window = $false
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 500
  $app.Refresh()
  if ($app.HasExited) { Fail "app exited during startup with code $($app.ExitCode)" }
  if ($app.MainWindowHandle -ne 0) { $window = $true; break }
}
if (-not $window) {
  Stop-Process -Id $app.Id -Force
  Fail 'app did not create a window within 45 seconds'
}
Pass "app window created (pid $($app.Id))"

# A window that appears and a process that dies a second later is still a broken first run.
Start-Sleep -Seconds 3
$app.Refresh()
if ($app.HasExited) { Fail "app exited right after showing a window (code $($app.ExitCode))" }
Stop-Process -Id $app.Id -Force
try { $app.WaitForExit(15000) | Out-Null } catch { }
if (Get-Process -Name 'zeidex-app' -ErrorAction SilentlyContinue) {
  Fail 'zeidex-app is still running after it was asked to stop'
}
Pass 'app stopped, no orphan process'

Write-Host 'uninstalling'
$un = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
if ($un.ExitCode -ne 0) { Fail "uninstaller exited $($un.ExitCode)" }
# NSIS copies the uninstaller to %TEMP% and removes the install directory a moment after the
# process returns, so wait for the file instead of reading the exit code as "all gone".
Wait-Gone -Path $exe -Seconds 60
if (Test-Path -LiteralPath $exe) { Fail "uninstall left the application behind: $exe" }
Wait-Gone -Path $InstallDir -Seconds 30
Pass 'uninstall removed the application'

if (Test-Path -LiteralPath $InstallDir) {
  $left = Get-ChildItem -LiteralPath $InstallDir -Recurse -Force
  if ($left) {
    $names = ($left | Select-Object -First 10 | ForEach-Object { $_.FullName }) -join ', '
    Fail "uninstall left $($left.Count) item(s) in ${InstallDir}: $names"
  }
  Remove-Item -LiteralPath $InstallDir -Force
}
Pass 'install directory is empty after uninstall'

Write-Host 'Windows install smoke test PASSED'
exit 0
