# Install Byebytes, use it, install it again over itself, and remove it. For a machine that is
# thrown away afterwards:
#
#     packaging/windows/try-installer.ps1 byebytes-1.0.0-windows-x64.msi 1.0.0
param([string]$Msi, [string]$Version)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This installs and removes Byebytes for real, so it runs only on GitHub.' }

$folder = "$env:LOCALAPPDATA\Programs\Byebytes"
$login = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Byebytes.lnk"

function Setup($what) {
    $run = Start-Process msiexec -ArgumentList "$what `"$((Resolve-Path $Msi).Path)`" /qn /norestart /l*v msi.log" -Wait -PassThru
    if ($run.ExitCode -ne 0) { Get-Content msi.log -Tail 80; throw "msiexec $what ended with $($run.ExitCode)" }
}
function Check($text, $yes) { if ($yes) { "  yes  $text" } else { Get-Content msi.log -Tail 80; throw "Not so: $text" } }
function Path { [string][Environment]::GetEnvironmentVariable('PATH', 'User') }
function AtLogin { [bool](Get-ItemProperty $login -Name 'dev.byebytes.agent' -ErrorAction SilentlyContinue) }
function Agent { Get-Process byebytes-agent -ErrorAction SilentlyContinue }

'Install it'
Setup '/i'
Check 'the command works' ((& "$folder\byebytes.exe" --version) -eq "byebytes $Version")
Check 'it is on the PATH' ((Path) -like "*$folder*")
Check 'it is in the Start menu' (Test-Path $menu)
Check 'the agent stays off' (-not (AtLogin) -and -not (Agent))

'Turn the agent on, and install it again over itself'
& "$folder\byebytes.exe" agent on
Start-Sleep 3
$before = (Agent).Id
Check 'the agent runs' ($null -ne $before)
Setup '/fvamus'
Start-Sleep 3
Check 'the agent was stopped, and runs again' ((Agent) -and (Agent).Id -ne $before)
Check 'it still starts at login' (AtLogin)

'Remove it'
Setup '/x'
Check 'the programs are gone' (-not (Test-Path $folder))
Check 'the agent does not run' (-not (Agent))
Check 'nothing starts at login' (-not (AtLogin))
Check 'it is off the PATH' ((Path) -notlike "*Byebytes*")
Check 'it is out of the Start menu' (-not (Test-Path $menu))
