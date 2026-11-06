# Windows-only targeted probe; the full acceptance remains check-server.sh.
# Creates only a private WSL /tmp fixture, mock login state, and no ledger.
# Requires PowerShell 7.3+ (.NET Task.WaitAsync), WSL Project and a prior build.
$ErrorActionPreference = 'Stop'
$probeDirectory = '/tmp/personal-hub-mcp-windows-' + [Guid]::NewGuid().ToString('N')
$probeConfig = "$probeDirectory/config.json"
$probeLogin = "$probeDirectory/state/login.json"
$probeState = "$probeDirectory/state"
$probeDatabase = "$probeDirectory/never-open.sqlite3"
$probeProcess = $null
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)

function Write-ProbeFile([string] $Path, [string] $Contents) {
    & wsl.exe -d Project -- install -m 600 /dev/null $Path
    if ($LASTEXITCODE -ne 0) { throw 'Could not prepare private probe file.' }
    $Contents | & wsl.exe -d Project -- tee -- $Path | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not create private probe file.' }
}
function Read-ProbeMessage {
    $line = $probeProcess.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(10)).GetAwaiter().GetResult()
    if ($null -eq $line) { throw 'MCP stdout ended before a protocol response.' }
    $message = $line | ConvertFrom-Json -AsHashtable
    if ($message.jsonrpc -ne '2.0') { throw 'Non-protocol output on stdout.' }
    return $message
}
function Send-ProbeMessage($Message) {
    $probeProcess.StandardInput.WriteLine(($Message | ConvertTo-Json -Depth 20 -Compress))
    $probeProcess.StandardInput.Flush()
}

try {
    & wsl.exe -d Project -- install -d -m 700 $probeDirectory
    if ($LASTEXITCODE -ne 0) { throw 'Could not create WSL probe directory.' }
    # Deliberately fake, confined to the private fixture and never used for auth.
    & wsl.exe -d Project -- install -d -m 700 $probeState
    if ($LASTEXITCODE -ne 0) { throw 'Could not create private mock state.' }
    Write-ProbeFile $probeLogin (@{format=1;service_url='http://127.0.0.1:1';client_id='mock';client_secret=('0'*64);session_token=('phub2.mock.'+('0'*64))}|ConvertTo-Json -Compress)
    Write-ProbeFile $probeConfig (@{
        service_url = 'http://127.0.0.1:1'
        state_dir = $probeState
        allow_writes = $false
        timeout_seconds = 1
    } | ConvertTo-Json -Compress)
    $start = [System.Diagnostics.ProcessStartInfo]::new()
    $start.FileName = "$env:WINDIR\System32\wsl.exe"
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($argument in @('-d','Project','--cd','/root/Project','--','env',"PERSONAL_HUB_DB_PATH=$probeDatabase",'/root/Project/target/debug/personal-hub','mcp','--config',$probeConfig)) {
        $start.ArgumentList.Add($argument)
    }
    $probeProcess = [System.Diagnostics.Process]::Start($start)
    $stderrTask = $probeProcess.StandardError.ReadToEndAsync()
    Send-ProbeMessage @{jsonrpc='2.0';id=1;method='initialize';params=@{protocolVersion='2025-11-25';capabilities=@{};clientInfo=@{name='windows-wsl-bridge-probe';version='1'}}}
    $initialized = Read-ProbeMessage
    if ($initialized.result.protocolVersion -ne '2025-11-25') { throw 'Unexpected negotiated protocol.' }
    Send-ProbeMessage @{jsonrpc='2.0';method='notifications/initialized'}
    Send-ProbeMessage @{jsonrpc='2.0';id=2;method='tools/list'}
    $listed = Read-ProbeMessage
    if ($listed.result.tools.Count -ne 22) { throw 'Unexpected readonly tools.' }
    Send-ProbeMessage @{jsonrpc='2.0';id=3;method='tools/call';params=@{name='connection_status';arguments=@{}}}
    $offline = Read-ProbeMessage
    if ($offline.result.structuredContent.error -ne 'service_unavailable') { throw 'Probe must stay disconnected from any real instance.' }
    $probeProcess.StandardInput.Close()
    if (-not $probeProcess.WaitForExit(10000)) { throw 'MCP did not exit after stdin closed.' }
    if ($probeProcess.ExitCode -ne 0) { throw 'MCP exit failed.' }
    if (-not [string]::IsNullOrEmpty($probeProcess.StandardOutput.ReadToEnd())) { throw 'Unexpected extra stdout.' }
    $stderr = $stderrTask.GetAwaiter().GetResult()
    if ($stderr.Contains('phub2.mock.') -or $stderr.Contains('private-body-marker') -or $stderr.Contains('starting Personal Hub')) { throw 'Sensitive or ordinary service diagnostics in MCP process.' }
    & wsl.exe -d Project -- test '!' -e $probeDatabase
    if ($LASTEXITCODE -ne 0) { throw 'MCP opened a database.' }
    [ordered]@{time_utc=[DateTimeOffset]::UtcNow.ToString('o');transport='Windows wsl.exe stdio';protocol='2025-11-25';tools=22;offline=$true;database_created=$false;exit_code=0} | ConvertTo-Json -Compress
}
finally {
    if ($null -ne $probeProcess -and -not $probeProcess.HasExited) {
        # Stop only the handle created here, after checking the expected executable
        # and the exact private database argument selected before launch.
        if ($probeProcess.MainModule.FileName -ne "$env:WINDIR\System32\wsl.exe" -or -not $start.ArgumentList.Contains("PERSONAL_HUB_DB_PATH=$probeDatabase")) { throw 'Probe process identity mismatch.' }
        $probeProcess.StandardInput.Close()
        if (-not $probeProcess.WaitForExit(5000)) { $probeProcess.Kill(); $probeProcess.WaitForExit() }
    }
    # Exact files and empty directories only; no recursive deletion or shell-built paths.
    & wsl.exe -d Project -- rm -f -- "$probeState/state.json" "$probeState/adapter.lock" $probeLogin $probeConfig
    foreach ($directory in @($probeState, $probeDirectory)) {
        & wsl.exe -d Project -- test -d $directory
        if ($LASTEXITCODE -eq 0) {
            & wsl.exe -d Project -- rmdir -- $directory
            if ($LASTEXITCODE -ne 0) { throw 'Probe cleanup incomplete.' }
        }
    }
    if ($null -ne $probeProcess) { $probeProcess.Dispose() }
}
