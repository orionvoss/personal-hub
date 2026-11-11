param(
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [string]$ReferenceTools = 'F:\work\AccountingApp\.tools'
)
$ErrorActionPreference = 'Stop'
$buildPath = [IO.Path]::GetFullPath($BuildRoot).TrimEnd('\')
$referencePath = [IO.Path]::GetFullPath($ReferenceTools).TrimEnd('\')
if ($buildPath.StartsWith('F:\work\AccountingApp', [StringComparison]::OrdinalIgnoreCase) -or
    $buildPath.StartsWith('\\') -or $buildPath.Length -lt 8) { throw 'Choose an independent local Windows build root.' }
New-Item -ItemType Directory -Path "$buildPath\.tools" -Force | Out-Null
foreach ($tool in @('jdk', 'android-sdk')) {
    if (!(Test-Path -LiteralPath "$referencePath\$tool")) { throw "Missing checked tool $tool" }
    & robocopy.exe "$referencePath\$tool" "$buildPath\.tools\$tool" /E /COPY:DAT /DCOPY:DAT /R:1 /W:1 /NFL /NDL /NJH /NJS /NP
    if ($LASTEXITCODE -ge 8) { throw "Tool copy failed: $tool" }
}
# Only public distributions and dependency artifacts; never user configs, AVDs, identities or signing.
foreach ($relative in @('wrapper\dists', 'caches\modules-2')) {
    & robocopy.exe "$referencePath\gradle-home\$relative" "$buildPath\.tools\gradle-home\$relative" /E /COPY:DAT /DCOPY:DAT /R:1 /W:1 /NFL /NDL /NJH /NJS /NP /XF *.lock *.lck
    if ($LASTEXITCODE -ge 8) { throw "Public cache copy failed: $relative" }
}
foreach ($directory in @('android-user', 'avd', 'temp', 'signing')) {
    New-Item -ItemType Directory -Path "$buildPath\.tools\$directory" -Force | Out-Null
}
Write-Output "Independent tools ready at $buildPath\.tools"
