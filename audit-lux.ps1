# Run from the repository root. Read-only checks, with local caches maintained by Cargo.
[CmdletBinding()]
param([switch]$IncludeLicenses)
$ErrorActionPreference='Stop'
if (!(Test-Path .\Cargo.lock) -or !(Test-Path .\crates\desktop)) {throw 'Run in the Lux repository root.'}
$results=[Collections.Generic.List[object]]::new()
function Invoke-LuxCheck([string]$Tool,[string[]]$Arguments,[string]$Prerequisite=$Tool,[switch]$Review) {
    $label="$Tool $($Arguments -join ' ')"
    Write-Host "`n> $label"
    if (!(Get-Command $Prerequisite -ErrorAction SilentlyContinue)) {
        $state="MISSING $Prerequisite"
    } else {
        & $Tool @Arguments
        $code=$LASTEXITCODE
        if ($Review -and $code -le 1) {$state=if ($code -eq 0) {'REVIEW matches'} else {'No matches'}}
        elseif ($code -eq 0) {$state='OK'}
        else {$state="CHECK exit $code"}
    }
    $results.Add([pscustomobject]@{Check=$label;Result=$state})
}
$previousPath=$env:Path
try {
$local=Join-Path $PSScriptRoot 'target\audit-tools'
if(Test-Path -LiteralPath $local) {$env:Path="$local;$previousPath"}
Invoke-LuxCheck cargo @('audit','--deny','unmaintained') cargo-audit
Invoke-LuxCheck cargo @('deny','--locked','check','advisories','bans','sources') cargo-deny
if ($IncludeLicenses) {Invoke-LuxCheck cargo @('deny','--locked','check','licenses') cargo-deny}
else {Write-Host 'License policy is separate. Run -IncludeLicenses to check it.'}
Invoke-LuxCheck gitleaks @('git','--redact=100','--log-opts=--all','.')
Invoke-LuxCheck gitleaks @('dir','--redact=100','--config','gitleaks-source.toml','.')
$patterns=@(
    '\bunsafe\b|\*(mut|const)\b|::(transmute(_copy)?|forget|from_raw(_parts(_mut)?)?|into_raw|assume_init|zeroed)\b|ManuallyDrop|NonNull|extern\s+"(C|system)"',
    'Command\s*::\s*new|ShellExecute|CreateProcess|runas|powershell|cmd\.exe|LoadLibrary|OpenProcessToken|AdjustTokenPrivileges|requireAdministrator|AllowSetForegroundWindow',
    '\.(join|push|canonicalize|with_file_name)\s*\(|PathBuf::from|File::(open|create)|fs::(write|rename|copy)|ResultFilePath|DownloadStarting',
    'WebMessageReceived|HostObject|with_ipc|with_custom_protocol|with_initialization_script|evaluate_script|WebResourceRequested|NavigationStarting|NewWindowRequested|add_[A-Z]|remove_[A-Z]|\.Close\(',
    'remote-debugging|devtools|--no-sandbox|disable-web-security|ignore-certificate-errors|TcpListener|0\.0\.0\.0|::bind\(|WEBVIEW2_|MCP'
)
foreach ($pattern in $patterns) {
    Invoke-LuxCheck rg @('-n','-i','-g','*.rs','-g','*.toml','-g','*.manifest','-g','!target/**','--',$pattern,'.') -Review
}
} finally { $env:Path=$previousPath }
$results | Format-Table Result,Check -Wrap
if ($results.Result -match '^(MISSING|CHECK)') {throw 'One or more checks failed or are unavailable. Review output before signing off.'}
