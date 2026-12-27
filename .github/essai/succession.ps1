# Quelqu'un a la version publiée, et installe celle-ci par-dessus.
param([string]$exe = "target\release\glassdesk.exe")
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$echecs = 0
function verifier($quoi, $ok, $note = "") { if ($ok) { "ok | $quoi $note" } else { "ÉCHEC | $quoi $note"; $script:echecs++ } }
$place = "$env:LOCALAPPDATA\Programs\GlassDesk\GlassDesk.exe"; $journal = "$env:APPDATA\GlassDesk\journal.txt"; $reglages = "$env:APPDATA\GlassDesk\reglages.json"
function lignes($quoi) { @(Get-Content $journal -Encoding UTF8 -ErrorAction SilentlyContinue | Where-Object { $_ -match $quoi }).Count }
function attendre($secondes, $quoi) { for ($i = 0; $i -lt $secondes * 2; $i++) { if (& $quoi) { return $true }; Start-Sleep -Milliseconds 500 }; return $false }
Remove-Item Env:GLASSDESK_* -ErrorAction SilentlyContinue
$v = gh release view --json tagName --jq .tagName
New-Item -ItemType Directory -Force essai\publiee | Out-Null
gh release download $v -p GlassDesk.exe -D essai\publiee --clobber
Start-Process essai\publiee\GlassDesk.exe
verifier "version publiée installée, barre habillée" (attendre 40 { (lignes "barre des tâches habillée") -ge 1 }) $v
Start-Sleep 3
# Les panneaux aussi : ouverts une fois, ces programmes de Windows sont habillés par la version publiée.
Add-Type -Namespace Win -Name Touches -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte touche, byte code, uint sens, System.UIntPtr plus);'
function touche([byte]$k, [uint32]$sens) { [Win.Touches]::keybd_event($k, 0, $sens, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
function ouvrir([byte]$k) { touche 0x5B 0; touche $k 0; touche $k 2; touche 0x5B 2; Start-Sleep 3; 1..2 | ForEach-Object { touche 0x1B 0; touche 0x1B 2; Start-Sleep 1 } }
function habilles($programme) { @((Get-Process $programme -ErrorAction SilentlyContinue).Modules.ModuleName | Where-Object { $_ -like "barre-*.dll" }) }
ouvrir 0x4E; ouvrir 0x41 # Windows + N, puis Windows + A.
"avant : notifications $(habilles ShellExperienceHost), son et Wi-Fi $(habilles ShellHost)"
# Sans rien changer aux réglages : la barre reste habillée, sans relancer l'explorateur.
$avant = @(Get-Process explorer).Id
Start-Process $exe
verifier "celle-ci la remplace, la barre reste habillée" (attendre 40 { (lignes "barre des tâches habillée") -ge 2 })
verifier "sans relancer l'explorateur" (@($avant | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }).Count -eq $avant.Count)
# Une version qui sait partir laisse tout de suite la place à celle-ci, dans le même explorateur.
$neuve = (Get-ChildItem "$env:LOCALAPPDATA\GlassDesk\barre-*.dll" | Sort-Object LastWriteTime | Select-Object -Last 1).Name
verifier "la nouvelle bibliothèque est entrée" ((attendre 15 { (Get-Process explorer).Modules.ModuleName -contains $neuve }) -or $v -in "v0.1.0", "v0.2.0") $neuve
function etat { $p = Get-Process ShellExperienceHost -ErrorAction SilentlyContinue; if ($p) { "$($p.Id) [$($p.Threads | Where-Object { $_.ThreadState -eq 'Wait' -and $_.WaitReason -eq 'Suspended' } | Measure-Object | ForEach-Object Count)/$($p.Threads.Count) endormis] $(($p.Modules.ModuleName | Where-Object { $_ -like 'barre-*' }) -join ' ')" } else { "absent" } }
function suivre($secondes, $quoi) { $t = [Diagnostics.Stopwatch]::StartNew(); $d = ""; while ($t.Elapsed.TotalSeconds -lt $secondes) { $e = etat; if ($e -ne $d) { "suivi | $quoi | $([Math]::Round($t.Elapsed.TotalSeconds, 2)) s | $e"; $d = $e }; Start-Sleep -Milliseconds 120 } }
function notifications { touche 0x5B 0; touche 0x4E 0; touche 0x4E 2; touche 0x5B 2 }
function fermer { 1..2 | ForEach-Object { touche 0x1B 0; touche 0x1B 2; Start-Sleep 1 } }
# Dès la toute première ouverture, et sans que ce programme de Windows s'arrête en se réveillant.
"suivi | après la mise à jour | $(etat)"
notifications; suivre 4 "première ouverture"
verifier "les notifications s'ouvrent dès la première fois, en verre" ((habilles ShellExperienceHost) -contains $neuve) "$(etat)"
fermer
ouvrir 0x4E; ouvrir 0x41 # Windows + N, puis Windows + A.
verifier "elle est aussi chez les notifications" ((habilles ShellExperienceHost) -contains $neuve) "$(habilles ShellExperienceHost)"
verifier "et chez le son et le Wi-Fi" ((habilles ShellHost) -contains $neuve) "$(habilles ShellHost)"
verifier "bon numéro de version" ((Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GlassDesk").DisplayVersion -ne $v.TrimStart("v"))
# Le nouvel aspect : au besoin, la barre est à relancer une fois.
Get-Process | Where-Object { $_.Path -eq $place } | Stop-Process -Force; Start-Sleep 2
$r = Get-Content $reglages -Raw -Encoding UTF8 | ConvertFrom-Json; $r.look = "Island"; $r | ConvertTo-Json -Depth 9 | Set-Content $reglages -Encoding utf8NoBOM
$n = lignes "barre des tâches habillée"
Start-Process $place "--discret"
$relancer = attendre 15 { (lignes "elle est à relancer") -ge 1 }
"ancienne version à relancer : $relancer"
if ($relancer) {
  Stop-Process -Name explorer -Force; Start-Sleep 4
  if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }
}
verifier "îlot en place" (attendre 60 { (lignes "barre des tâches habillée") -gt $n })
Get-Content $journal -Encoding UTF8 | ForEach-Object { "journal | $_" }
# GlassDesk s'en va pendant que ce programme dort : il doit se réveiller comme si de rien n'était.
$null = attendre 25 { (etat) -match "\[(\d+)/\1 " }
$qui = (Get-Process ShellExperienceHost -ErrorAction SilentlyContinue).Id
"suivi | avant le départ | $(etat)"
$d = Start-Process $place "--desinstaller --discret" -PassThru; $null = $d.Handle; $null = $d.WaitForExit(60000)
notifications; suivre 5 "GlassDesk parti"
verifier "GlassDesk parti, les notifications s'ouvrent toujours" ($qui -and (Get-Process ShellExperienceHost -ErrorAction SilentlyContinue).Id -eq $qui) "$qui, $(etat)"
fermer
"échecs : $echecs"
exit $echecs
