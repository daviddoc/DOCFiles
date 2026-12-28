# Actualizar de verdad en Windows: aviso, descarga, sustituir el .exe en marcha, reiniciar esperando al anterior y borrar el que se aparta.
# Lo publicado sale de un servidor de aqui: solo lo admite el ejecutable de prueba.
$ErrorActionPreference = 'Stop'
$d = "$(New-Item -ItemType Directory -Force 'C:\prueba-act')"; $pub = "$(New-Item -ItemType Directory -Force 'C:\publicado')"
$v = "$(New-Item -ItemType Directory -Force "$pub\v99.0.0")"; Copy-Item target\debug\docfiles.exe "$d\docfiles.exe"; New-Item -ItemType File -Force "$d\portable.flag" | Out-Null
# La nueva es la misma con algo detras: se abre igual, y se distingue.
$b = [IO.File]::ReadAllBytes("$d\docfiles.exe"); [IO.File]::WriteAllBytes("$v\docfiles.exe", $b + [byte[]](78, 85, 69, 86, 65))
$env:DOCFILES_PUBLICADO = 'http://127.0.0.1:2130/'; $env:DOCFILES_COMPILACION = '5'; $env:DOCFILES_DIBUJO = 'procesador'
$env:PYTHONUTF8 = '1'
python scripts/publicar.py manifiesto "$v\docfiles.exe" windows x64 v99.0.0
if ($LASTEXITCODE) { exit 1 }
# Lo que contestaria GitHub.
$web0 = 'http://127.0.0.1:2130/v99.0.0'
$archivos = Get-ChildItem $v | Where-Object Name -like 'DOCFiles-*' | ForEach-Object { @{ name = $_.Name; size = $_.Length; browser_download_url = "$web0/$($_.Name)" } }
@{ tag_name = 'v99.0.0'; draft = $false; prerelease = $false; body = "### Mejoras`n`n- Una mejora de **prueba**."; published_at = '2026-12-26T19:33:37Z'; html_url = 'https://github.com/daviddoc/DOCFiles/releases/tag/v99.0.0'; assets = @($archivos) } | ConvertTo-Json -Depth 5 | Set-Content "$pub\latest.json" -Encoding utf8NoBOM
Get-Content "$pub\latest.json"
$web = Start-Process python "-m http.server 2130 --bind 127.0.0.1 --directory $pub" -PassThru -WindowStyle Hidden; Start-Sleep 3
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$fallos = 0
function Foto {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $m = New-Object IO.MemoryStream; $i.Save($m, [System.Drawing.Imaging.ImageFormat]::Jpeg)
  "PANTALLA $([Convert]::ToBase64String($m.ToArray()))"
}
function Comprobar($que, $bien) { if ($bien) { "OK    $que" } else { "FALLO $que"; $script:fallos++; Foto } }
Add-Type 'using System; using System.Runtime.InteropServices; public static class F { [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); }'
# Delante, y solo si no lo esta: con el AppActivate de WScript se perdia a veces el Ctrl de la tecla siguiente.
function Delante($h) { for ($i = 0; $i -lt 20 -and [F]::GetForegroundWindow() -ne $h; $i++) { [F]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 200 } }
function Pulsar($k, $s = 1.2) { Delante (Vivo).MainWindowHandle; Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep $s }
function Vivo { Get-Process docfiles -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1 }
function Suma($f) { (Get-FileHash $f).Hash }
function Listo { $w = [Diagnostics.Stopwatch]::StartNew(); while (-not (Vivo) -and $w.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 300 }; Start-Sleep 6 }
# Ajustes, y desde el final hasta la fila de actualizar.
function Actualizar { Pulsar '^,'; Pulsar '{END}{UP 7}'; Foto; Pulsar '{ENTER}' 1; Pulsar '{ESC}' 6 }

$vieja = Suma "$d\docfiles.exe"; $nueva = Suma "$v\docfiles.exe"; $lista = "$v\DOCFiles-windows-x64.json"; $json = Get-Content $lista -Raw
Start-Process "$d\docfiles.exe" "$pwd\docs"; Listo
Foto
# Lo que no es lo publicado no se pone.
Set-Content $lista ($json -replace '"sha256": "..', '"sha256": "00') -NoNewline
Get-Process docfiles | Stop-Process; Start-Sleep 2
Start-Process "$d\docfiles.exe" "$pwd\docs"; Listo
$antes = (Vivo).Id
Actualizar; Foto
Comprobar 'Una descarga cambiada no se pone' ((Suma "$d\docfiles.exe") -eq $vieja -and (Vivo).Id -eq $antes -and -not (Test-Path "$d\.DOCFiles.nuevo"))
# Una carpeta donde no se puede escribir.
Set-Content $lista $json -NoNewline
icacls $d /deny "$($env:USERNAME):(WD,AD)" | Out-Null
Get-Process docfiles | Stop-Process; Start-Sleep 2
Start-Process "$d\docfiles.exe" "$pwd\docs"; Listo
Actualizar; Foto
Comprobar 'Sin permiso en la carpeta, sigue la de antes' ((Suma "$d\docfiles.exe") -eq $vieja -and (Vivo))
icacls $d /remove:d $env:USERNAME | Out-Null
# La buena. Al lado, una ayuda de otra version.
Set-Content "$d\ayuda.html" '<title>Ayuda de DOCFiles</title> vieja'
$antes = (Vivo).Id
Actualizar; Listo
Foto
Comprobar 'La nueva esta en su sitio' ((Suma "$d\docfiles.exe") -eq $nueva)
Comprobar 'Se ha vuelto a abrir, y la de antes ha acabado' ((Vivo) -and (Vivo).Id -ne $antes -and -not (Get-Process -Id $antes -ErrorAction SilentlyContinue))
Comprobar 'Hay una sola' (@(Get-Process docfiles | Where-Object MainWindowHandle -ne 0).Count -eq 1)
Comprobar 'No queda nada apartado' (-not (Get-ChildItem $d -Force | Where-Object Name -match '\.old|\.nuevo'))
$lf = { param($f) [IO.File]::ReadAllText($f) -replace "`r`n", "`n" }
Comprobar 'La ayuda de la carpeta se pone al dia' ((& $lf "$d\ayuda.html") -ceq (& $lf "$pwd\docs\ayuda.html") -and -not (Test-Path "$d\LICENCIAS.txt"))
Comprobar 'Conserva la configuracion' (Test-Path "$d\sesion.toml")
Get-ChildItem $d -Force | ForEach-Object Name
Get-Process docfiles -ErrorAction SilentlyContinue | Stop-Process; $web | Stop-Process
if ($fallos) { exit 1 }
