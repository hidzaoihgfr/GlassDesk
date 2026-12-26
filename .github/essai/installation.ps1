# GlassDesk installé comme par quelqu'un qui double-clique dessus : copie, raccourci, démarrage avec Windows, icône près de l'horloge,
# mise à jour, puis retrait complet.
param([string]$exe = "target\release\glassdesk.exe")
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public class Fen {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  delegate bool F(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(F f, IntPtr p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDesktopWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("user32.dll")] static extern IntPtr LoadIcon(IntPtr m, IntPtr id);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr LoadLibraryEx(string f, IntPtr r, uint o);
  [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr m);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  static string T(Func<IntPtr, StringBuilder, int, int> f, IntPtr h) { var s = new StringBuilder(200); f(h, s, 200); return s.ToString(); }
  /// Fenêtre visible d'un programme, portant ce titre.
  public static IntPtr Visible(uint pid, string titre) { IntPtr x = IntPtr.Zero; EnumWindows((h, p) => { uint q; GetWindowThreadProcessId(h, out q); if (q == pid && IsWindowVisible(h) && T(GetWindowText, h) == titre) { x = h; return false; } return true; }, IntPtr.Zero); return x; }
  public static IntPtr Classe(string c) { return Classe(c, false); }
  public static IntPtr Classe(string c, bool vue) { IntPtr x = IntPtr.Zero; EnumWindows((h, p) => { if (T(GetClassName, h) == c && (!vue || IsWindowVisible(h))) { x = h; return false; } return true; }, IntPtr.Zero); return x; }
  /// L'icône que le programme montre près de l'horloge est bien dedans, sous le numéro 1.
  public static bool Icone(string f) { var m = LoadLibraryEx(f, IntPtr.Zero, 2); var ok = m != IntPtr.Zero && LoadIcon(m, (IntPtr)1) != IntPtr.Zero; if (m != IntPtr.Zero) FreeLibrary(m); return ok; }
}
"@
$echecs = 0
function verifier($quoi, $ok, $note = "") { if ($ok) { "ok | $quoi $note" } else { "ÉCHEC | $quoi $note"; $script:echecs++ } }
function attendre($secondes, $quoi) { for ($i = 0; $i -lt $secondes * 5; $i++) { $r = & $quoi; if ($r) { return $r }; Start-Sleep -Milliseconds 200 }; return $null }
$maison = "$env:LOCALAPPDATA\Programs\GlassDesk"; $place = "$maison\GlassDesk.exe"
$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"; $fiche = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GlassDesk"
$raccourci = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\GlassDesk.lnk"
Add-Type -AssemblyName System.Drawing
function photo($nom, $h) {
  $r = New-Object Fen+R; $null = [Fen]::GetWindowRect($h, [ref]$r); $b = New-Object Drawing.Bitmap ($r.r - $r.l), ($r.b - $r.t)
  $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.l, $r.t, 0, 0, $b.Size); $g.Dispose()
  $m = New-Object IO.MemoryStream; $b.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
  [Convert]::ToBase64String($m.ToArray()) -split '(.{300})' | Where-Object { $_ } | ForEach-Object { "$nom|$_" }
}
function tourne { @(Get-Process | Where-Object { $_.Path -eq $place }) }
function fenetre { $p = tourne; if ($p.Count) { $h = [Fen]::Visible($p[0].Id, "GlassDesk"); if ($h -ne [IntPtr]::Zero) { $h } } }
Remove-Item Env:GLASSDESK_* -ErrorAction SilentlyContinue

$tele = "$pwd\essai\telechargements"; New-Item -ItemType Directory -Force $tele | Out-Null
Copy-Item $exe "$tele\GlassDesk.exe"
verifier "icône dans le programme" ([Fen]::Icone("$tele\GlassDesk.exe"))
# Des réglages déjà là sont repris.
New-Item -ItemType Directory -Force "$env:APPDATA\GlassDesk" | Out-Null
'{"look":"Island","choice":{"Scene":"route"},"news":"0.9.0"}' | Set-Content "$env:APPDATA\GlassDesk\reglages.json" -Encoding utf8NoBOM
Start-Process "$tele\GlassDesk.exe"
$h = attendre 30 { fenetre }
verifier "copié à sa place" (Test-Path $place)
verifier "un seul GlassDesk, celui qui est installé" ((tourne).Count -eq 1 -and -not (Get-Process | Where-Object { $_.Path -eq "$tele\GlassDesk.exe" }))
verifier "raccourci dans le menu Démarrer" (Test-Path $raccourci)
verifier "démarre avec Windows" ((Get-ItemProperty $run -ErrorAction SilentlyContinue).GlassDesk -eq "`"$place`" --discret")
verifier "dans les applications installées" ((Get-ItemProperty $fiche -ErrorAction SilentlyContinue).DisplayName -eq "GlassDesk") (Get-ItemProperty $fiche -ErrorAction SilentlyContinue).DisplayVersion
verifier "fenêtre ouverte" ($null -ne $h)
if ($h) {
  Start-Sleep 3
  photo PHOTO13 $h
  photo PHOTO15 ([Fen]::GetDesktopWindow())
  $id = (tourne)[0].Id
  $null = [Fen]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
  # Sans carte graphique, ces machines rament : le temps qu'elle met est noté.
  $t = [Diagnostics.Stopwatch]::StartNew(); $null = attendre 15 { -not (fenetre) }; $t.Stop()
  Start-Sleep 2
  verifier "fenêtre fermée, GlassDesk toujours là" ((tourne).Count -eq 1 -and -not (fenetre)) "en $([Math]::Round($t.Elapsed.TotalSeconds, 1)) s, $((tourne).Count) GlassDesk"
  verifier "icône près de l'horloge" ([Fen]::Classe("GlassDeskZone") -ne [IntPtr]::Zero)
  $p = (tourne)[0]; $avant = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 10; $p.Refresh()
  "au repos : $([Math]::Round($p.PrivateMemorySize64 / 1MB)) Mo, $([Math]::Round(($p.TotalProcessorTime.TotalMilliseconds - $avant) / 100, 2)) % d'un cœur"
  Start-Process $place
  verifier "relancé : la même fenêtre revient" ((attendre 15 { fenetre }) -and (tourne).Count -eq 1 -and (tourne)[0].Id -eq $id)
}
function quitter { $z = [Fen]::Classe("GlassDeskZone"); if ($z -ne [IntPtr]::Zero) { $null = [Fen]::PostMessage($z, 0x8003, [IntPtr]::Zero, [IntPtr]::Zero) }; attendre 15 { (tourne).Count -eq 0 } }

# Clic droit sur l'icône : le menu s'affiche, et « Quitter » le ferme vraiment.
$null = [Fen]::SetCursorPos(500, 420)
$null = [Fen]::PostMessage([Fen]::Classe("GlassDeskZone"), 0x8001, [IntPtr]::Zero, [IntPtr]0x0205)
$menu = attendre 10 { $x = [Fen]::Classe("#32768", $true); if ($x -ne [IntPtr]::Zero) { $x } }
verifier "menu de l'icône" ($null -ne $menu)
if ($menu) {
  Start-Sleep 1; photo PHOTO14 $menu
  $r = New-Object Fen+R; $null = [Fen]::GetWindowRect($menu, [ref]$r)
  $null = [Fen]::SetCursorPos([int](($r.l + $r.r) / 2), $r.b - 14); Start-Sleep -Milliseconds 400
  [Fen]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [Fen]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
verifier "« Quitter » dans le menu" (attendre 15 { (tourne).Count -eq 0 })
$null = quitter

# Mise à jour : le même programme, un peu plus long, annoncé sous un autre numéro.
$annonce = "$pwd\essai\annonce"; New-Item -ItemType Directory -Force $annonce | Out-Null
function annoncer($version) {
  [IO.File]::WriteAllBytes("$annonce\GlassDesk.exe", [IO.File]::ReadAllBytes($place) + [Text.Encoding]::ASCII.GetBytes("version $version"))
  $h = (Get-FileHash "$annonce\GlassDesk.exe").Hash
  @{ version = $version; url = "https://github.com/hidzaoihgfr/GlassDesk/releases/download/v$version/GlassDesk.exe"; sha256 = $h } | ConvertTo-Json | Set-Content "$annonce\version.json" -Encoding utf8NoBOM
  $h
}
function empreinte { (Get-FileHash $place -ErrorAction SilentlyContinue).Hash }
$neuf = annoncer "9.9.9"
$env:GLASSDESK_ANNONCE = $annonce
Start-Process $place "--discret"; Start-Sleep 5
verifier "démarrage discret, sans fenêtre" ((tourne).Count -eq 1 -and -not (fenetre))
$id = (tourne)[0].Id
$fait = attendre 75 { (empreinte) -eq $neuf -and (tourne).Count -eq 1 -and (tourne)[0].Id -ne $id }
verifier "mise à jour en place, GlassDesk relancé" $fait
Start-Sleep 12
verifier "ancienne version effacée" (-not (Test-Path "$maison\GlassDesk.ancien.exe") -and -not (Test-Path "$maison\GlassDesk.nouveau.exe"))
verifier "toujours sans fenêtre" (-not (fenetre))
$id = (tourne)[0].Id; Start-Sleep 45
verifier "ne se remet pas à jour en boucle" ((tourne).Count -eq 1 -and (tourne)[0].Id -eq $id)

# GlassDesk toujours occupé, puis PC éteint net : la version déjà prise passe au démarrage suivant.
$null = quitter
$neuf = annoncer "9.9.10"
Start-Process $place
$pris = attendre 60 { Test-Path "$maison\GlassDesk.nouveau.exe" }; Start-Sleep 25
verifier "la mise à jour attend que la fenêtre soit fermée" ($pris -and (fenetre) -and (empreinte) -ne $neuf)
tourne | Stop-Process -Force; Start-Sleep 3
# Arrêté net, sans pouvoir ranger : la barre des tâches redevient normale toute seule.
photo PHOTO16 ([Fen]::GetDesktopWindow())
Start-Process $place "--discret"
verifier "version déjà prise, en place au démarrage suivant" (attendre 25 { (empreinte) -eq $neuf -and (tourne).Count -eq 1 -and (Test-Path "$maison\GlassDesk.ancien.exe") -eq $false })
verifier "réglages gardés" ((Get-Content "$env:APPDATA\GlassDesk\reglages.json" -Raw | ConvertFrom-Json).choice.Scene -eq "route")
Get-Content "$env:APPDATA\GlassDesk\journal.txt" -Encoding UTF8 | ForEach-Object { "journal | $_" }
Remove-Item Env:GLASSDESK_ANNONCE

# Retrait complet.
$d = Start-Process $place "--desinstaller --discret" -PassThru; $null = $d.Handle
verifier "désinstallation finie" ($d.WaitForExit(60000)) "code $($d.ExitCode)"
Start-Sleep 6
verifier "plus rien de lancé" ((tourne).Count -eq 0)
verifier "dossier retiré" (-not (Test-Path $maison))
verifier "raccourci, démarrage et fiche retirés" (-not (Test-Path $raccourci) -and -not (Get-ItemProperty $run -ErrorAction SilentlyContinue).GlassDesk -and -not (Test-Path $fiche))
verifier "réglages effacés" (-not (Test-Path "$env:APPDATA\GlassDesk"))
verifier "fonds effacés, ou promis à la prochaine session" (-not (Test-Path "$env:LOCALAPPDATA\GlassDesk") -or (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce" -ErrorAction SilentlyContinue).GlassDesk)
Get-ChildItem "$env:LOCALAPPDATA\GlassDesk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object { "reste | $($_.FullName)" }
"échecs : $echecs"
exit $echecs
