# Update Byebytes the way it updates itself on Windows: the installed copy gets a release from a
# folder, proves where it is from, and starts its installer. For a machine that is thrown away
# afterwards:
#
#     packaging/windows/try-update.ps1 <folder with the files of a release> 1.0.0
#
# The release has to be signed, and the programs in it have to know the key. So this works for the
# files of a version tag, and for nothing else.
param([string]$Files, [string]$Version)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This installs and removes Byebytes for real, so it runs only on GitHub.' }

$Files = (Resolve-Path $Files).Path
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$msi = Join-Path $Files "byebytes-$Version-windows-$arch.msi"
$folder = "$env:LOCALAPPDATA\Programs\Byebytes"
$data = "$env:LOCALAPPDATA\Byebytes"

function Setup($what) {
    $run = Start-Process msiexec -ArgumentList "$what `"$msi`" /qn /norestart /l*v msi.log" -Wait -PassThru
    if ($run.ExitCode -ne 0) { Get-Content msi.log -Tail 80; throw "msiexec $what ended with $($run.ExitCode)" }
}
function Check($text, $yes) {
    if ($yes) { return "  yes  $text" }
    # What the installer that Byebytes started wrote down.
    if (Test-Path "$data\update\installer.log") { Get-Content "$data\update\installer.log" -Tail 80 }
    throw "Not so: $text"
}
function Agent { Get-Process byebytes-agent -ErrorAction SilentlyContinue }
function Installer { Get-Process msiexec -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -ne 0 } }
# Run the program, and give back all that it said and how it ended.
function Byebytes {
    $ErrorActionPreference = 'Continue'
    $said = (& "$folder\byebytes.exe" @args 2>&1 | Out-String)
    [pscustomobject]@{ Said = $said; Code = $LASTEXITCODE }
}

'Install it, and turn the agent on'
Setup '/i'
& "$folder\byebytes.exe" agent on
Start-Sleep 3
$before = (Agent).Id
Check 'the agent runs' ($null -ne $before)

'What is not proven changes nothing'
$other = Join-Path $env:RUNNER_TEMP 'other'
Copy-Item $Files $other -Recurse
Add-Content (Join-Path $other "byebytes-$Version-windows-$arch.msi") 'x'
$run = Byebytes update --from $other
Check 'a changed file is refused' ($run.Code -ne 0 -and $run.Said -match 'is not the file that the release lists')
Remove-Item $other -Recurse
Copy-Item $Files $other -Recurse
Remove-Item (Join-Path $other 'SHA256SUMS.minisig')
$run = Byebytes update --from $other
Check 'a release without a signature is refused' ($run.Code -ne 0 -and $run.Said -match 'is missing')
Check 'the agent was left alone' ((Agent).Id -eq $before)

'Let it update itself'
$run = Byebytes update --from $Files
Check 'it says that the installer runs' ($run.Code -eq 0 -and $run.Said -match "installer for Byebytes $([regex]::Escape($Version)) is running")
# The installer goes on by itself. It stops the agent, and starts it again at the end.
$until = (Get-Date).AddMinutes(3)
while ((Get-Date) -lt $until -and (-not (Agent) -or (Agent).Id -eq $before -or (Installer))) { Start-Sleep 2 }
Start-Sleep 3
Check 'the installer ended' (-not (Installer))
Check 'the agent was stopped, and runs again' ((Agent) -and (Agent).Id -ne $before)
Check 'the command works' ((& "$folder\byebytes.exe" --version) -eq "byebytes $Version")

'Remove it'
Setup '/x'
Check 'the programs are gone' (-not (Test-Path $folder))
Check 'the agent does not run' (-not (Agent))
if (Test-Path $data) { Remove-Item $data -Recurse -Force }
