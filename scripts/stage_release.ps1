param(
    [string]$Version = "0.1.0",
    [string]$SentryDsn = $env:SENTRY_DSN,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$DistDir = Join-Path $Root "dist"
$StageDir = Join-Path $DistDir "stage"

Write-Host "==> Staging OpenControl v$Version" -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "==> Building Rust backend (release)..." -ForegroundColor Cyan
    Push-Location $Root
    try {
        if ($SentryDsn) { $env:OPENCONTROL_SENTRY_DSN = $SentryDsn }
        cargo build --release -p opencontrol-service -p opencontrol-lite
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        Pop-Location
    }

    Write-Host "==> Building Flutter Windows UI (release)..." -ForegroundColor Cyan
    Push-Location (Join-Path $Root "ui")
    try {
        flutter pub get
        $flutterArgs = @("build", "windows", "--release", "--build-name=$Version")
        if ($SentryDsn) { $flutterArgs += "--dart-define=SENTRY_DSN=$SentryDsn" }
        & flutter @flutterArgs
        if ($LASTEXITCODE -ne 0) { throw "flutter build windows failed" }
    } finally {
        Pop-Location
    }
}

if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$FlutterRelease = Join-Path $Root "ui\build\windows\x64\runner\Release"
if (-not (Test-Path $FlutterRelease)) {
    throw "Flutter release output not found at $FlutterRelease"
}
Copy-Item -Path (Join-Path $FlutterRelease "*") -Destination $StageDir -Recurse -Force

$ServiceExe = Join-Path $Root "target\release\opencontrol-service.exe"
if (-not (Test-Path $ServiceExe)) {
    throw "Service executable not found at $ServiceExe"
}
Copy-Item -Path $ServiceExe -Destination $StageDir -Force

$LiteExe = Join-Path $Root "target\release\opencontrol-lite.exe"
if (-not (Test-Path $LiteExe)) {
    throw "Lite UI executable not found at $LiteExe"
}
Copy-Item -Path $LiteExe -Destination $StageDir -Force
Copy-Item -Path (Join-Path $Root "LICENSE") -Destination $StageDir -Force
Copy-Item -Path (Join-Path $Root "THIRD_PARTY_NOTICES.md") -Destination $StageDir -Force

# Portable ZIP
$ZipPath = Join-Path $DistDir "OpenControl-v$Version-windows-x64-portable.zip"
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Write-Host "==> Creating portable archive: $ZipPath" -ForegroundColor Cyan
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal

# Inno Setup Installer (if available)
$Iscc = Get-Command "iscc" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (-not $Iscc) {
    $DefaultIscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    if (Test-Path $DefaultIscc) { $Iscc = $DefaultIscc }
}

if ($Iscc) {
    Write-Host "==> Building Inno Setup installer..." -ForegroundColor Cyan
    $IssFile = Join-Path $Root "installer\opencontrol.iss"
    & $Iscc "/DAppVersion=$Version" $IssFile
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }
} else {
    Write-Warning "Inno Setup (iscc) not found; skipping .exe installer build."
}

# Generate SHA256SUMS.txt
$SumFile = Join-Path $DistDir "SHA256SUMS.txt"
$Artifacts = Get-ChildItem -Path $DistDir -File | Where-Object { $_.Extension -in ".exe", ".zip" }
$Lines = foreach ($f in $Artifacts) {
    $hash = (Get-FileHash -Path $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $($f.Name)"
}
$Lines | Set-Content -Path $SumFile -Encoding UTF8

Write-Host "==> Release staging complete in $DistDir" -ForegroundColor Green
