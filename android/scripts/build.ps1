param(
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [string[]]$Tasks = @('assembleDebug', 'testDebugUnitTest')
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
$source = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..')).TrimEnd('\')
$destination = Join-Path $script:PhubBuildRoot 'source'
New-Item -ItemType Directory -Path $destination -Force | Out-Null
# Source is authoritative. Remove only previously copied source files no longer present,
# after proving every resolved target remains inside this dedicated source copy.
$manifest = Join-Path $script:PhubBuildRoot 'source-files.txt'
$files = Get-ChildItem -LiteralPath $source -File -Recurse | Where-Object {
    $_.FullName -notmatch '[\\/](build|\.gradle|\.kotlin|\.tools|artifacts|verification)[\\/]' -and $_.Name -ne 'local.properties'
}
$relative = @($files | ForEach-Object { $_.FullName.Substring($source.Length + 1) })
if (Test-Path -LiteralPath $manifest) {
    foreach ($prior in (Get-Content -LiteralPath $manifest)) {
        if ($relative -notcontains $prior) {
            $target = [IO.Path]::GetFullPath((Join-Path $destination $prior))
            if (!$target.StartsWith($destination + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Source manifest escapes build copy' }
            if (Test-Path -LiteralPath $target -PathType Leaf) { Remove-Item -LiteralPath $target }
        }
    }
}
foreach ($file in $files) {
    $target = Join-Path $destination $file.FullName.Substring($source.Length + 1)
    New-Item -ItemType Directory -Path (Split-Path -Parent $target) -Force | Out-Null
    Copy-Item -LiteralPath $file.FullName -Destination $target -Force
}
$relative | Set-Content -LiteralPath $manifest -Encoding utf8
$sdkPath = $env:ANDROID_HOME.Replace('\', '/').Replace(':', '\:')
"sdk.dir=$sdkPath" | Set-Content -LiteralPath "$destination\local.properties" -Encoding ascii
if ($env:GRADLE_USER_HOME -ne "$script:PhubBuildRoot\.tools\gradle-home") { throw 'Cache isolation failed' }
$debugKey = Join-Path $env:ANDROID_USER_HOME 'personal-hub-debug.keystore'
if (!(Test-Path -LiteralPath $debugKey)) {
    $keyBytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($keyBytes) } finally { $rng.Dispose() }
    $env:PHUB_ANDROID_SIGNING_PASSWORD = [Convert]::ToBase64String($keyBytes)
    Set-Content -LiteralPath (Join-Path $env:ANDROID_USER_HOME 'development-signing-password.txt') -Value $env:PHUB_ANDROID_SIGNING_PASSWORD -Encoding ascii -NoNewline
    & "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -keystore $debugKey -storepass:env PHUB_ANDROID_SIGNING_PASSWORD -keypass:env PHUB_ANDROID_SIGNING_PASSWORD -alias androiddebugkey -keyalg RSA -keysize 3072 -validity 10000 -dname 'CN=Personal Hub Development,O=Local Testing,C=ZZ'
    if ($LASTEXITCODE -ne 0) { throw 'Independent development key creation failed' }
}
if (!$env:PHUB_ANDROID_SIGNING_PASSWORD) { throw 'Independent development signing password file is missing; preserve the existing key and restore its local password file.' }
Push-Location $destination
try {
    & .\gradlew.bat @Tasks --console=plain --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Gradle failed: $LASTEXITCODE" }
} finally { Pop-Location }
