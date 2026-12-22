# Windows PowerShell 5.1 or PowerShell 7. No elevation needed for your own processes.
[CmdletBinding()]
param(
    [ValidatePattern('^[\w .-]+$')][string]$ProcessName = 'lux',
    [ValidateRange(0,2147483647)][int]$RootProcessId = 0,
    [ValidateRange(0,86400)][int]$LoopSeconds = 0,
    [ValidateRange(0,604800)][int]$DurationSeconds = 0,
    [string]$CsvPath
)
$ErrorActionPreference = 'Stop'
if ($DurationSeconds -and !$LoopSeconds) { throw 'Set -LoopSeconds to a positive sample interval.' }
$image = ($ProcessName -replace '\.exe$','') + '.exe'
if ($LoopSeconds -and !$CsvPath) {
    $CsvPath = Join-Path (Get-Location) ("lux-ram-{0}.csv" -f (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
}
if ($CsvPath) {
    if (Test-Path -LiteralPath $CsvPath) { throw "Choose a new CSV path. Already exists: $CsvPath" }
    Write-Host "CSV $CsvPath"
}
function Get-LuxRole([string]$Line) {
    if (!$Line) { return 'unknown' }
    if ($Line -notmatch '(?:^|\s)"?--type="?([a-z0-9_-]+)') { return 'browser' }
    $kind = $Matches[1]
    if ($kind -eq 'gpu-process') {return 'gpu'}
    if ($kind -eq 'utility' -and $Line -match '--utility-sub-type="?network\.mojom\.NetworkService') {return 'network'}
    return $kind
}
function New-LuxRow($Scope,$RootId,$Id,$ParentId,$Type,$Count,$Working,$Private,$Resident,$Missing) {
    [pscustomobject][ordered]@{
        TimestampUtc=$stamp; Sample=$sample; Scope=$Scope; RootPID=$RootId; PID=$Id; ParentPID=$ParentId
        Role=$Type; Count=$Count; WorkingSet64MB=[math]::Round($Working / 1MB,3)
        PrivateMemorySize64MB=[math]::Round($Private / 1MB,3)
        PrivateResidentMB=if ($null -ne $Resident) {[math]::Round($Resident / 1MB,3)}
        Unreadable=$Missing
    }
}
$clock=[Diagnostics.Stopwatch]::StartNew()
$sample=0
$next=0
do {
    $sample++
    $stamp=[datetime]::UtcNow.ToString('o')
    # Traverse intermediaries as well. Never print or log raw command lines.
    $all=Get-CimInstance Win32_Process -Property Name,ProcessId,ParentProcessId,CreationDate
    $roots=@($all | Where-Object { $_.Name -eq $image -and (!$RootProcessId -or $_.ProcessId -eq $RootProcessId) })
    if (!$roots.Count) {
        if ($sample -eq 1) {throw "No matching $image process. Launch Lux first."}
        Write-Warning 'Host exited. Monitoring stopped.'
        break
    }
    $children=@{}
    foreach ($node in $all) {
        $key=[int]$node.ParentProcessId
        if (!$children.ContainsKey($key)) { $children[$key]=[Collections.Generic.List[object]]::new() }
        $children[$key].Add($node)
    }
    $roles=@{}
    foreach ($web in (Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -Property ProcessId,CommandLine)) {
        $roles[[int]$web.ProcessId]=Get-LuxRole $web.CommandLine
    }
    $resident=@{}
    try {
        foreach ($counter in (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess,WorkingSetPrivate)) {
            if ($null -ne $counter.WorkingSetPrivate) { $resident[[int]$counter.IDProcess]=[long]$counter.WorkingSetPrivate }
        }
    } catch { if($sample -eq 1){Write-Warning 'Private working set unavailable. This optional column will be blank.'} }
    $rows=[Collections.Generic.List[object]]::new()
    $seen=@{}
    $missing=0
    foreach ($root in $roots) {
        $queue=[Collections.Generic.Queue[object]]::new()
        $queue.Enqueue($root)
        while ($queue.Count) {
            $node=$queue.Dequeue()
            $id=[int]$node.ProcessId
            if ($seen.ContainsKey($id)) {continue}
            $seen[$id]=$true
            foreach ($child in $children[$id]) {
                if ($child.CreationDate -and $node.CreationDate -and $child.CreationDate -lt $node.CreationDate) {continue}
                if ($child.Name -ne $image) {$queue.Enqueue($child)}
            }
            if ($node.Name -eq $image) {$role='host'}
            elseif ($node.Name -eq 'msedgewebview2.exe') {
                $role=$roles[$id]
                if (!$role) {$role='unknown'}
            } else {continue}
            $proc=$null
            try {
                $proc=[Diagnostics.Process]::GetProcessById($id)
                if ($proc.ProcessName + '.exe' -ne $node.Name) {throw 'Process changed'}
                if ($node.CreationDate -and [math]::Abs(($proc.StartTime - $node.CreationDate).TotalMilliseconds) -gt 1000) {throw 'PID reused'}
                $working=$proc.WorkingSet64
                $privateBytes=$proc.PrivateMemorySize64
            } catch { $missing++; continue }
            finally { if ($proc) {$proc.Dispose()} }
            $rows.Add((New-LuxRow 'Process' $root.ProcessId $id $node.ParentProcessId $role 1 $working $privateBytes $resident[$id] 0))
        }
    }
    $processRows=$rows.ToArray()
    foreach ($group in ($processRows | Group-Object Role)) {
        $set=$group.Group
        $ws=($set | Measure-Object WorkingSet64MB -Sum).Sum
        $priv=($set | Measure-Object PrivateMemorySize64MB -Sum).Sum
        $res=if (@($set | Where-Object {$null -eq $_.PrivateResidentMB}).Count -eq 0) {($set | Measure-Object PrivateResidentMB -Sum).Sum * 1MB}
        $rows.Add((New-LuxRow 'Role' $null $null $null $group.Name $group.Count ($ws*1MB) ($priv*1MB) $res 0))
    }
    $ws=($processRows | Measure-Object WorkingSet64MB -Sum).Sum
    $priv=($processRows | Measure-Object PrivateMemorySize64MB -Sum).Sum
    $res=if (!$missing -and $processRows.Count -and !@($processRows | Where-Object {$null -eq $_.PrivateResidentMB}).Count) {($processRows | Measure-Object PrivateResidentMB -Sum).Sum * 1MB}
    $rows.Add((New-LuxRow 'Total' $null $null $null 'all' $processRows.Count ($ws*1MB) ($priv*1MB) $res $missing))
    if ($CsvPath) {
        $options=@{LiteralPath=$CsvPath; Encoding='UTF8'; Append=$true; Delimiter=','}
        if ($PSVersionTable.PSVersion.Major -lt 6) {$options.NoTypeInformation=$true}
        $rows | ForEach-Object {
            $copy=$_.PSObject.Copy()
            foreach ($column in 'WorkingSet64MB','PrivateMemorySize64MB','PrivateResidentMB') {
                if ($null -ne $copy.$column) {
                    $copy.$column=$copy.$column.ToString('0.000',[Globalization.CultureInfo]::InvariantCulture)
                }
            }
            $copy
        } | Export-Csv @options
    }
    Write-Host "$stamp  Sample $sample  Unreadable or exited: $missing"
    $rows | Format-Table Scope,RootPID,PID,ParentPID,Role,Count,WorkingSet64MB,PrivateMemorySize64MB,PrivateResidentMB -AutoSize | Out-String -Width 200 | Write-Host
    if (!$LoopSeconds) {break}
    $next+=$LoopSeconds
    if ($next -lt $clock.Elapsed.TotalSeconds) {$next=[math]::Ceiling($clock.Elapsed.TotalSeconds)}
    if ($DurationSeconds -and $next -ge $DurationSeconds) {break}
    Start-Sleep -Milliseconds ([int][math]::Max(0,($next-$clock.Elapsed.TotalSeconds)*1000))
} while (!$DurationSeconds -or $clock.Elapsed.TotalSeconds -lt $DurationSeconds)
