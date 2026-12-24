# Quelqu'un a la version publiée, et installe celle-ci par-dessus : la barre doit changer sans redémarrer Windows.
param([string]$exe = "target\release\glassdesk.exe")
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$echecs = 0
function verifier($quoi, $ok, $note = "") { if ($ok) { "ok | $quoi $note" } else { "ÉCHEC | $quoi $note"; $script:echecs++ } }
$place = "$env:LOCALAPPDATA\Programs\GlassDesk\GlassDesk.exe"; $journal = "$env:APPDATA\GlassDesk\journal.txt"
function habillee { @(Get-Content $journal -Encoding UTF8 -ErrorAction SilentlyContinue | Where-Object { $_ -match "barre des tâches habillée" }).Count }
Remove-Item Env:GLASSDESK_* -ErrorAction SilentlyContinue
$v = gh release view --json tagName --jq .tagName
New-Item -ItemType Directory -Force essai\publiee | Out-Null
gh release download $v -p GlassDesk.exe -D essai\publiee --clobber
Start-Process essai\publiee\GlassDesk.exe
for ($i = 0; $i -lt 60 -and (habillee) -lt 1; $i++) { Start-Sleep -Milliseconds 500 }
verifier "version publiée installée, barre habillée" ((habillee) -ge 1) $v
Start-Sleep 3
# Les réglages de l'ancienne, avec le nouvel aspect.
$r = Get-Content "$env:APPDATA\GlassDesk\reglages.json" -Raw | ConvertFrom-Json
Start-Process $exe
for ($i = 0; $i -lt 80 -and (habillee) -lt 2; $i++) { Start-Sleep -Milliseconds 500 }
verifier "celle-ci la remplace, et rhabille la barre" ((habillee) -ge 2)
verifier "bon numéro de version" ((Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GlassDesk").DisplayVersion -ne $v.TrimStart("v"))
Get-Content $journal -Encoding UTF8 | ForEach-Object { "journal | $_" }
$d = Start-Process $place "--desinstaller --discret" -PassThru; $null = $d.Handle; $null = $d.WaitForExit(60000)
"échecs : $echecs"
exit $echecs
