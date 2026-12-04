# Kounter 1-command installer / updater for Windows (PowerShell)
# Usage:
#   $env:KOUNTER_REPO="org/kounter"; irm https://raw.githubusercontent.com/<org>/<repo>/main/scripts/install.ps1 | iex
# Or replace YOUR_ORG/kounter below once pushed to GitHub.

$ErrorActionPreference = 'Stop'

$Repo = if ($env:KOUNTER_REPO) { $env:KOUNTER_REPO } else { 'YOUR_ORG/kounter' }
if ($Repo -eq 'YOUR_ORG/kounter') {
  Write-Error "Hay dat bien `$env:KOUNTER_REPO='org/repo' hoac sua mac dinh trong scripts/install.ps1"
  exit 1
}

Write-Host "==> Dang kiem tra ban Kounter moi nhat tu github.com/$Repo ..." -ForegroundColor Cyan
$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'Kounter-Updater' }

$Asset = $Release.assets | Where-Object { $_.name -match 'setup\.exe$' } | Select-Object -First 1
if (-not $Asset) {
  $Asset = $Release.assets | Where-Object { $_.name -match '\.msi$' } | Select-Object -First 1
}
if (-not $Asset) {
  Write-Error "Khong tim thay bo cai Windows (.exe/.msi) trong ban release moi nhat."
  exit 1
}

$InstallerPath = Join-Path $env:TEMP $Asset.name
Write-Host "==> Dang tai $($Asset.name)..." -ForegroundColor Cyan
Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $InstallerPath

Write-Host "==> Dang dong Kounter (neu dang chay)..." -ForegroundColor Yellow
Get-Process -Name 'figma-agy-studio', 'Kounter' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1

Write-Host "==> Dang cai dat / cap nhat Kounter..." -ForegroundColor Cyan
if ($InstallerPath.EndsWith('.msi')) {
  Start-Process -FilePath 'msiexec.exe' -ArgumentList "/i `"$InstallerPath`" /passive" -Wait
} else {
  Start-Process -FilePath $InstallerPath -ArgumentList '/S' -Wait
}

Remove-Item -Path $InstallerPath -Force -ErrorAction SilentlyContinue
Write-Host "==> Cap nhat Kounter thanh cong!" -ForegroundColor Green

$ExePath = Join-Path $env:LOCALAPPDATA 'Kounter\figma-agy-studio.exe'
if (Test-Path $ExePath) {
  Start-Process -FilePath $ExePath
}
