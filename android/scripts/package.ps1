param(
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [string]$Version = '0.2.0-dev'
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
if ($Version -notmatch '^[A-Za-z0-9._-]+$') { throw 'Invalid version directory' }
$destination = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\artifacts\$Version"))
New-Item -ItemType Directory -Path $destination -Force | Out-Null
$items = @()
foreach ($scope in @('time','finance','material','mail','vault')) {
    $apk = "$script:PhubBuildRoot\source\$scope\build\outputs\apk\debug\$scope-debug.apk"
    if (!(Test-Path -LiteralPath $apk -PathType Leaf)) { throw "Build the $scope APK first" }
    $metadata = (& "$env:ANDROID_HOME\build-tools\36.0.0\aapt2.exe" dump badging $apk) -join [Environment]::NewLine
    if ($LASTEXITCODE -ne 0 -or $metadata -notmatch "package: name='dev\.personalhub\.$scope'" -or $metadata -notmatch "versionName='$([Regex]::Escape($Version))'") { throw "Package identity/version mismatch: $scope" }
    if ($metadata -notmatch "versionCode='([0-9]+)'") { throw "Missing version code: $scope" }
    $versionCode = [int]$Matches[1]
    & "$env:JAVA_HOME\bin\java.exe" --enable-native-access=ALL-UNNAMED -jar "$env:ANDROID_HOME\build-tools\36.0.0\lib\apksigner.jar" verify $apk
    if ($LASTEXITCODE -ne 0) { throw "APK signature failed: $scope" }
    $name = "personal-hub-$scope-$Version.apk"
    $target = Join-Path $destination $name
    Copy-Item -LiteralPath $apk -Destination $target -Force
    $items += [PSCustomObject]@{
        module=$scope; applicationId="dev.personalhub.$scope"; version=$Version; versionCode=$versionCode
        minSdk=29; targetSdk=36; build='development-debug'; file=$name
        bytes=(Get-Item -LiteralPath $target).Length; sha256=(Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}
$items | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $destination 'manifest.json') -Encoding utf8
($items | ForEach-Object { "$($_.sha256)  $($_.file)" }) | Set-Content -LiteralPath (Join-Path $destination 'SHA256SUMS.txt') -Encoding ascii
$items | Format-Table module,applicationId,bytes,sha256 -AutoSize
Write-Output "Development APKs verified and copied to $destination"
