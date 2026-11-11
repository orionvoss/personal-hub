param([string]$BuildRoot = 'F:\work\PersonalHubAndroid')
$ErrorActionPreference = 'Stop'
$script:PhubBuildRoot = [IO.Path]::GetFullPath($BuildRoot).TrimEnd('\')
if ($script:PhubBuildRoot.StartsWith('\\') -or $script:PhubBuildRoot.StartsWith('F:\work\AccountingApp', [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe build root' }
$env:JAVA_HOME = "$script:PhubBuildRoot\.tools\jdk"
$env:ANDROID_HOME = "$script:PhubBuildRoot\.tools\android-sdk"
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:ANDROID_USER_HOME = "$script:PhubBuildRoot\.tools\android-user"
$env:ANDROID_AVD_HOME = "$script:PhubBuildRoot\.tools\avd"
$env:ANDROID_EMULATOR_HOME = $env:ANDROID_USER_HOME
$env:GRADLE_USER_HOME = "$script:PhubBuildRoot\.tools\gradle-home"
$env:TEMP = "$script:PhubBuildRoot\.tools\temp"
$env:TMP = $env:TEMP
$env:PATH = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:ANDROID_HOME\cmdline-tools\latest\bin;$env:ANDROID_HOME\emulator;$env:PATH"
if (!(Test-Path -LiteralPath "$env:JAVA_HOME\bin\java.exe")) { throw 'Run bootstrap.ps1 first' }


$passwordFile = Join-Path $env:ANDROID_USER_HOME 'development-signing-password.txt'
if (Test-Path -LiteralPath $passwordFile) { $env:PHUB_ANDROID_SIGNING_PASSWORD = (Get-Content -LiteralPath $passwordFile -Raw).Trim() }
