# De petits logiciels que Windows ne connaît pas, posés dans des dossiers comme on le fait soi-même.
# Chacun montre, dans le titre de sa fenêtre, le dossier d'où il est parti.
New-Item -ItemType Directory -Force essai | Out-Null
$code = @"
using System; using System.Drawing; using System.IO; using System.Windows.Forms;
static class P {
  [STAThread] static void Main() {
    Application.Run(new Form { Text = "Parti depuis " + Directory.GetCurrentDirectory(), Size = new Size(640, 260), StartPosition = FormStartPosition.CenterScreen, BackColor = Color.FromArgb(24, 26, 31) });
  }
}
"@
$cobaye = "$pwd\essai\cobaye.exe"
Add-Type -TypeDefinition $code -OutputAssembly $cobaye -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms, System.Drawing
if (-not (Test-Path $cobaye)) { "cobaye introuvable"; exit 1 }
$outil = "$env:USERPROFILE\Downloads\Outil Zephyr"
$jeu = "C:\Jeux\Rocket Arena"
New-Item -ItemType Directory -Force $outil, $jeu, "$env:USERPROFILE\Documents\Papiers", "$env:USERPROFILE\Desktop" | Out-Null
Copy-Item $cobaye "$outil\zephyr.exe"
Copy-Item $cobaye "$jeu\start.exe"
Copy-Item $cobaye "$jeu\unins000.exe"
Set-Content "$jeu\moteur.dll" "x"
Set-Content "$env:USERPROFILE\Documents\Papiers\Facture Zephyr.txt" "Une facture."
"cobayes prêts"
