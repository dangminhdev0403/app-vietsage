[CmdletBinding()]
param(
    [switch]$DebugBuild
)

$ErrorActionPreference = "Stop"

function Resolve-ToolPath {
    param(
        [string]$EnvName,
        [string[]]$Candidates
    )

    $current = [Environment]::GetEnvironmentVariable($EnvName)
    if (-not [string]::IsNullOrWhiteSpace($current) -and (Test-Path -LiteralPath $current)) {
        return $current
    }

    foreach ($candidate in $Candidates) {
        if ([string]::IsNullOrWhiteSpace($candidate)) {
            continue
        }
        if (Test-Path -LiteralPath $candidate) {
            return $candidate
        }
    }

    throw "Unable to resolve $EnvName. Set $EnvName in your environment or install the required SDK."
}

function Invoke-Step {
    param(
        [string]$Label,
        [scriptblock]$Action
    )

    Write-Host ""
    Write-Host "==> $Label" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "Step failed ($Label) with exit code $LASTEXITCODE."
    }
}

$repoRoot = Split-Path -Parent $PSScriptRoot

# 1. Resolve JAVA_HOME, ANDROID_HOME, ANDROID_NDK_HOME
$javaCandidates = @(
    "C:\Program Files\Eclipse Adoptium\jdk-17.0.21.10002-hotspot"
)
$adoptiumDir = "C:\Program Files\Eclipse Adoptium"
if (Test-Path -LiteralPath $adoptiumDir) {
    $discoveredJdks = Get-ChildItem -LiteralPath $adoptiumDir -Directory -Filter "jdk-17*" -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        Select-Object -ExpandProperty FullName
    if ($discoveredJdks) {
        $javaCandidates += $discoveredJdks
    }
}
$javaCandidates += "C:\Program Files\Android\Android Studio\jbr"

$env:JAVA_HOME = Resolve-ToolPath -EnvName "JAVA_HOME" -Candidates $javaCandidates

$androidSdkCandidates = @(
    $env:ANDROID_SDK_ROOT,
    (Join-Path $env:LOCALAPPDATA "Android\Sdk")
)
$env:ANDROID_HOME = Resolve-ToolPath -EnvName "ANDROID_HOME" -Candidates $androidSdkCandidates
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME

$ndkCandidates = @(
    (Join-Path $env:ANDROID_HOME "ndk\27.2.12479018")
)
$ndkRoot = Join-Path $env:ANDROID_HOME "ndk"
if (Test-Path -LiteralPath $ndkRoot) {
    $discoveredNdks = Get-ChildItem -LiteralPath $ndkRoot -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        Select-Object -ExpandProperty FullName
    if ($discoveredNdks) {
        $ndkCandidates += $discoveredNdks
    }
}
$env:ANDROID_NDK_HOME = Resolve-ToolPath -EnvName "ANDROID_NDK_HOME" -Candidates $ndkCandidates

# Ensure Java and Cargo bins are on PATH
$javaBin = Join-Path $env:JAVA_HOME "bin"
if ($env:PATH -notlike "*$javaBin*") {
    $env:PATH = "$javaBin;$env:PATH"
}
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if ((Test-Path -LiteralPath $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

Write-Host "Using JAVA_HOME        = $($env:JAVA_HOME)"
Write-Host "Using ANDROID_HOME     = $($env:ANDROID_HOME)"
Write-Host "Using ANDROID_NDK_HOME = $($env:ANDROID_NDK_HOME)"

Push-Location -LiteralPath $repoRoot
try {
    # 2. Rust tests and clippy
    Invoke-Step -Label "Running cargo test" -Action {
        cargo test
    }

    Invoke-Step -Label "Running cargo clippy" -Action {
        cargo clippy --all-targets -- -D warnings
    }

    # 3. Cross-compile libvietsage_core.so (arm64-v8a release)
    Invoke-Step -Label "Building libvietsage_core.so (arm64-v8a release)" -Action {
        cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build --release --lib
    }

    # 4. Build Android APK via Gradle wrapper
    $gradleTask = if ($DebugBuild) { "assembleDebug" } else { "assembleRelease" }
    $androidDir = Join-Path $repoRoot "android"
    Invoke-Step -Label "Running gradlew.bat $gradleTask" -Action {
        Push-Location -LiteralPath $androidDir
        try {
            & ".\gradlew.bat" $gradleTask
        } finally {
            Pop-Location
        }
    }

    # 5. Report output APK path and size in MB
    if ($DebugBuild) {
        $apkPath = Join-Path $repoRoot "android\app\build\outputs\apk\debug\app-debug.apk"
    } else {
        $apkPath = Join-Path $repoRoot "android\app\build\outputs\apk\release\app-release.apk"
    }

    if (-not (Test-Path -LiteralPath $apkPath)) {
        throw "Expected APK not found at: $apkPath"
    }

    $apkInfo = Get-Item -LiteralPath $apkPath
    $sizeMb = [Math]::Round($apkInfo.Length / 1MB, 2)

    Write-Host ""
    Write-Host "Build succeeded!" -ForegroundColor Green
    Write-Host "APK Path : $($apkInfo.FullName)"
    Write-Host "APK Size : $sizeMb MB ($($apkInfo.Length) bytes)"
} finally {
    Pop-Location
}
