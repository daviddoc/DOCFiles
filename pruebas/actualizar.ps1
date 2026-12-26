# Actualizar de verdad en Windows: aviso, descarga, sustituir el .exe en marcha, reiniciar esperando al anterior y borrar el que se aparta.
# Lo publicado sale de un servidor de aqui: solo lo admite el ejecutable de prueba.
$ErrorActionPreference = 'Stop'
$d = "$(New-Item -ItemType Directory -Force 'C:\prueba-act')"; $pub = "$(New-Item -ItemType Directory -Force 'C:\publicado')"
Copy-Item target\debug\docfiles.exe "$d\docfiles.exe"; New-Item -ItemType File -Force "$d\portable.flag" | Out-Null
# La nueva es la misma con algo detras: se abre igual, y se distingue.
$b = [IO.File]::ReadAllBytes("$d\docfiles.exe"); [IO.File]::WriteAllBytes("$pub\DOCFiles.exe", $b + [byte[]](78, 85, 69, 86, 65))
$env:DOCFILES_PUBLICADO = 'http://127.0.0.1:2130/'; $env:DOCFILES_COMPILACION = '5'; $env:DOCFILES_DIBUJO = 'procesador'
$env:GITHUB_RUN_NUMBER = '6'; $env:SOLO_JSON = '1'
& 'C:\Program Files\Git\bin\bash.exe' herramientas/publicar.sh /c/publicado/DOCFiles.exe windows
if ($LASTEXITCODE) { exit 1 }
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
$ws = New-Object -ComObject WScript.Shell
function Pulsar($k, $s = 1.2) { $ws.AppActivate((Vivo).Id) | Out-Null; Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep $s }
function Vivo { Get-Process docfiles -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1 }
function Suma($f) { (Get-FileHash $f).Hash }
function Listo { $w = [Diagnostics.Stopwatch]::StartNew(); while (-not (Vivo) -and $w.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 300 }; Start-Sleep 6 }
# Ajustes, y desde el final hasta la fila de actualizar.
function Actualizar { Pulsar '^,'; Pulsar '{END}{UP 4}'; Foto; Pulsar '{ENTER}' 1; Pulsar '{ESC}' 6 }

$vieja = Suma "$d\docfiles.exe"; $nueva = Suma "$pub\DOCFiles.exe"; $json = Get-Content "$pub\DOCFiles-windows.json" -Raw
Start-Process "$d\docfiles.exe" "$pwd\docs"; Listo
Foto
# Lo que no es lo publicado no se pone.
Set-Content "$pub\DOCFiles-windows.json" ($json -replace '"sha256": "..', '"sha256": "00') -NoNewline
Get-Process docfiles | Stop-Process; Start-Sleep 2
Start-Process "$d\docfiles.exe" "$pwd\docs"; Listo
$antes = (Vivo).Id
Actualizar; Foto
Comprobar 'Una descarga cambiada no se pone' ((Suma "$d\docfiles.exe") -eq $vieja -and (Vivo).Id -eq $antes -and -not (Test-Path "$d\.DOCFiles.nuevo"))
# Una carpeta donde no se puede escribir.
Set-Content "$pub\DOCFiles-windows.json" $json -NoNewline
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
