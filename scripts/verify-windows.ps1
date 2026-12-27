[CmdletBinding()]
param(
    [string]$Executable,
    [switch]$Live,
    [switch]$BuildOnly
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Run on Windows x64.' }
if ($BuildOnly -and ($Live -or $Executable)) { throw 'BuildOnly requires a source build.' }
$root = Split-Path -Parent $PSScriptRoot
if (!$Executable) {
    Push-Location $root
    try {
        $target = 'x86_64-pc-windows-msvc'
        if (!(Get-Command fxc.exe -ErrorAction SilentlyContinue) -and !$env:GPUI_FXC_PATH) {
            $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
            $fxc = Get-ChildItem "$sdk\*\x64\fxc.exe" | Sort-Object FullName -Descending | Select-Object -First 1
            if (!$fxc) { throw 'Install the Windows SDK or set GPUI_FXC_PATH to fxc.exe.' }
            $env:GPUI_FXC_PATH = $fxc.FullName
        }
        cargo test --locked --target $target -p singularity-platform -p singularity-bridge -p singularity-desktop
        if ($LASTEXITCODE) { throw 'Desktop tests failed.' }
        cargo build --locked --release --target $target -p singularity-desktop
        if ($LASTEXITCODE) { throw 'MSVC release build failed.' }
        $metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
        $Executable = Join-Path $metadata.target_directory "$target\release\singularity-desktop.exe"
        Write-Output "Built $Executable"
        if ($BuildOnly) { return }
    } finally { Pop-Location }
}
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$probe.Start()
$port = $probe.LocalEndpoint.Port
$probe.Stop()
$base = "http://127.0.0.1:$port"
$dir = Join-Path $env:LOCALAPPDATA ("Singularity-Smoke-" + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $dir
$info = [Diagnostics.ProcessStartInfo]::new()
$info.FileName = $Executable
$info.WorkingDirectory = Split-Path -Parent $Executable
$info.UseShellExecute = $false
foreach ($key in @($info.EnvironmentVariables.Keys)) {
    if ($key -like 'SG_*') { $info.EnvironmentVariables.Remove($key) }
}
$info.EnvironmentVariables['SG_DIR'] = $dir
$info.EnvironmentVariables['PORT'] = "$port"
if (!$Live) { $info.EnvironmentVariables['SG_DEMO'] = '1' }
$app = $null
try {
    $app = [Diagnostics.Process]::Start($info)
    $limit = [DateTime]::UtcNow.AddSeconds(60)
    do {
        Start-Sleep -Milliseconds 400
        $app.Refresh()
        if ($app.HasExited) { throw "Early exit $($app.ExitCode)" }
        $ready = $app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq 'Singularity' -and $app.Responding
        if ($ready) {
            $owner = Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue
            if ($owner.OwningProcess -contains $app.Id) { break }
        }
        if ([DateTime]::UtcNow -ge $limit) { throw 'Window or gateway startup timeout.' }
    } while ($true)
    if ((Invoke-RestMethod "$base/health" -TimeoutSec 5).status -ne 'ok') { throw 'Health failed.' }
    foreach ($api in 'openai','claude') {
        $catalog = Invoke-RestMethod "$base/$api/v1/models" -TimeoutSec 10
        if ($catalog.data -isnot [array]) { throw "$api model list missing" }
        if ($api -eq 'openai') { $openai = $catalog.data }
        if ($api -eq 'claude' -and $catalog.data.Count -gt 9) { throw 'Too many Claude names' }
        if ($catalog.data.id -contains 'codex' -or $catalog.data.id -contains 'claude-codex' -or $catalog.data.id -contains 'default') {
            throw "$api returned a request-only default"
        }
    }
    Write-Output "PASS GPUI window, gateway and catalogs on $base"
    if ($Live) {
        if (!$openai.Count) { throw 'No OpenAI model available for the live test.' }
        $body = @{model=$openai[0].id;stream=$true;messages=@(@{role='user';content='Return only the decimal sum of 615 and 237. Do not use tools.'})} | ConvertTo-Json -Depth 6
        $r = Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$base/openai/v1/chat/completions" -ContentType 'application/json' -Body $body -TimeoutSec 150
        $stream = $r.Content
        if ($stream -is [byte[]]) { $stream = [Text.Encoding]::UTF8.GetString($stream) }
        $answer = ''
        foreach ($line in ($stream -split "`n")) {
            if ($line.StartsWith('data: {')) {
                $item = $line.Substring(6) | ConvertFrom-Json
                foreach ($choice in $item.choices) { $answer += $choice.delta.content }
            }
        }
        if ($answer.Trim() -ne '852' -or !$stream.Contains('data: [DONE]')) { throw 'Unexpected Codex stream.' }
        $child = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)" | Where-Object { $_.CommandLine -match 'app-server' }
        if (!$child) { throw 'Codex App Server process missing.' }
        Write-Output 'PASS live Codex App Server and SSE completion'
    }
} finally {
    if ($app -and !$app.HasExited) {
        $null = $app.CloseMainWindow()
        if (!$app.WaitForExit(8000)) { $app.Kill(); $app.WaitForExit(); Write-Warning 'Forced exit' }
    }
    Remove-Item -LiteralPath $dir -Force -Recurse
}
