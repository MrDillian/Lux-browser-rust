# Windows x64 only. Release hashes pinned from the upstream GitHub release metadata.
$ErrorActionPreference='Stop'
$tools=Join-Path $PSScriptRoot 'target\audit-tools'
[void][IO.Directory]::CreateDirectory($tools)
function Install-LuxTool([string]$Name,[string]$Url,[string]$Sha256) {
    $out=Join-Path $tools "$Name.exe"
    $archive=Join-Path $tools ($Url.Split('/')[-1])
    if (!(Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive).Hash -ne $Sha256) {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $archive -TimeoutSec 120
    }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $Sha256) {throw "Digest mismatch for $Name"}
    $folder=Join-Path $tools ([guid]::NewGuid().ToString())
    [void][IO.Directory]::CreateDirectory($folder)
    tar.exe -xf $archive -C $folder
    if ($LASTEXITCODE) {throw "Cannot unpack $Name"}
    $exe=@(Get-ChildItem -LiteralPath $folder -Recurse -File -Filter "$Name.exe")
    if ($exe.Count -ne 1) {throw "Unexpected archive layout for $Name"}
    Copy-Item -LiteralPath $exe[0].FullName -Destination $out
    Write-Host "Verified and installed $out"
}
Install-LuxTool cargo-audit 'https://github.com/rustsec/rustsec/releases/download/cargo-audit/v0.23.0/cargo-audit-x86_64-pc-windows-msvc-v0.23.0.zip' 'aafeb61206730029601a72e669a12231f8674427e6248d02f6cb382cb36d56b4'
Install-LuxTool cargo-deny 'https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-pc-windows-msvc.tar.gz' '244ce1116e926a0c16dec32fffcaac92f6580c14768c8609c3be6861291d724c'
Install-LuxTool gitleaks 'https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_windows_x64.zip' 'd29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e'
