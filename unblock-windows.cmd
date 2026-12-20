@echo off
setlocal

set "AAC_DIR=%~dp0"
set "AAC_NO_PAUSE="
if /i "%~1"=="--no-pause" set "AAC_NO_PAUSE=1"

powershell.exe -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference = 'Stop';" ^
  "$dir = $env:AAC_DIR;" ^
  "$exes = @(Get-ChildItem -LiteralPath $dir -Filter 'many-ai-cli*.exe' -File -ErrorAction SilentlyContinue);" ^
  "$dlls = @(Get-ChildItem -LiteralPath $dir -Filter '*.dll' -File -ErrorAction SilentlyContinue);" ^
  "$targets = @($exes) + @($dlls);" ^
  "if ($exes.Count -eq 0) {" ^
  "  Write-Host '[ERROR] No many-ai-cli executables found in:' $dir;" ^
  "  Write-Host '  - Extract the .zip to a normal folder before running this script.';" ^
  "  Write-Host '  - If already extracted, Microsoft Defender or antivirus may have quarantined the .exe.';" ^
  "  Write-Host '    Check Windows Security -> Virus & threat protection -> Protection history.';" ^
  "  exit 1" ^
  "};" ^
  "foreach ($expected in @('many-ai-cli.exe', 'many-ai-cli-launcher.exe')) {" ^
  "  if (-not (Test-Path -LiteralPath (Join-Path $dir $expected))) {" ^
  "    Write-Host \"[WARN] $expected is missing in $dir (incomplete zip extraction or Defender quarantine).\"" ^
  "  }" ^
  "};" ^
  "function Test-ZoneId([string]$p) { return [bool](Get-Item -LiteralPath $p -Stream Zone.Identifier -ErrorAction SilentlyContinue) };" ^
  "$hadError = $false;" ^
  "foreach ($f in $targets) {" ^
  "  $before = Test-ZoneId $f.FullName;" ^
  "  if ($before) {" ^
  "    Write-Host \"[BLOCKED] $($f.Name) (Zone.Identifier found)\"" ^
  "  } else {" ^
  "    Write-Host \"[OK]      $($f.Name) (already unblocked)\"" ^
  "  }" ^
  "  try {" ^
  "    Unblock-File -LiteralPath $f.FullName;" ^
  "  } catch {" ^
  "    Write-Host \"[FAIL]    $($f.Name): $($_.Exception.Message)\";" ^
  "    $hadError = $true;" ^
  "    continue" ^
  "  }" ^
  "  $after = Test-ZoneId $f.FullName;" ^
  "  if ($after) {" ^
  "    Write-Host \"[FAIL]    $($f.Name): Zone.Identifier is still present (check folder permissions or read-only media).\";" ^
  "    $hadError = $true" ^
  "  } elseif ($before) {" ^
  "    Write-Host \"[UNBLOCK] $($f.Name) (verified clear)\"" ^
  "  }" ^
  "};" ^
  "$self = Join-Path $dir 'unblock-windows.cmd';" ^
  "if ((Test-Path -LiteralPath $self) -and (Test-ZoneId $self)) {" ^
  "  try { Unblock-File -LiteralPath $self } catch {}" ^
  "};" ^
  "if ($hadError) { exit 1 }"

if errorlevel 1 (
  echo.
  echo Failed to unblock many-ai-cli executables in:
  echo "%AAC_DIR%"
  echo.
  if not defined AAC_NO_PAUSE pause
  exit /b 1
)

echo.
echo Done. Mark-of-the-Web (Zone.Identifier) is verified clear.
echo.
echo Note:
echo   - Unblock-File clears Mark-of-the-Web only; it does not bypass Smart App Control or org policies.
echo   - If an .exe disappears or fails to start, check Windows Security ^> Protection history (Defender quarantine).
echo   - The dashboard opens in your normal browser (Chrome / Edge / Firefox; WebView2 is not required).
echo.
echo Next steps (this script does not launch many-ai-cli):
echo   1. Recommended: Open a terminal in this folder and run:
echo        .\many-ai-cli.exe setup
echo      (Creates the "MANY-AI-CLI" desktop shortcut and avoids Explorer SmartScreen dialogs.)
echo   2. Or start manually:
echo        .\many-ai-cli.exe           (starts Hub and opens the browser)
echo        .\many-ai-cli-launcher.exe  (WSL / SSH launcher)
echo.
if not defined AAC_NO_PAUSE pause
