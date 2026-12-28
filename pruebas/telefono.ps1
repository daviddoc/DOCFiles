# La ventana con un telefono de mentira (ver crates/core-remote/src/phone/wpd/pega.rs), en un ejecutable de prueba que lo lleva dentro.
$ErrorActionPreference = 'Stop'
$t = 'C:\telefono'; $d = New-Item -ItemType Directory -Force 'C:\prueba-tel'; $here = New-Item -ItemType Directory -Force 'C:\datos-tel'
$env:DOCFILES_USB = $t; $env:DOCFILES_DIBUJO = 'procesador'
Remove-Item $t -Recurse -Force -ErrorAction SilentlyContinue
$cam = New-Item -ItemType Directory -Force "$t\Almacenamiento interno\DCIM\Camera"; New-Item -ItemType Directory -Force "$t\Tarjeta SD" | Out-Null
Copy-Item target\debug\docfiles.exe $d; New-Item -ItemType File -Force "$d\portable.flag" | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
1..6 | ForEach-Object { $i = New-Object System.Drawing.Bitmap 800, 600; $g = [System.Drawing.Graphics]::FromImage($i); $g.Clear([System.Drawing.Color]::FromArgb(40 * $_, 90, 250 - 40 * $_)); $i.Save("$cam\IMG_$_.jpg", [System.Drawing.Imaging.ImageFormat]::Jpeg) }
Set-Content "$here\de aquí.txt" 'hola' -Encoding utf8
$fallos = 0
function Foto {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $m = New-Object IO.MemoryStream; $i.Save($m, [System.Drawing.Imaging.ImageFormat]::Jpeg)
  "PANTALLA $([Convert]::ToBase64String($m.ToArray()))"
}
function Comprobar($que, $bien) { if ($bien) { "OK    $que" } else { "FALLO $que"; $script:fallos++; Foto } }
function Ir($r) { & "$d\docfiles.exe" $r; Start-Sleep 3 }
Add-Type 'using System; using System.Runtime.InteropServices; public static class F { [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); }'
# Delante, y solo si no lo esta: con el AppActivate de WScript se perdia a veces el Ctrl de la tecla siguiente.
function Delante($h) { for ($i = 0; $i -lt 20 -and [F]::GetForegroundWindow() -ne $h; $i++) { [F]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 200 } }
function Pulsar($k, $s = 1.5) { $p.Refresh(); Delante $p.MainWindowHandle; Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep $s }

Set-Content "$t\.orden" 'bloqueado'
$p = Start-Process "$d\docfiles.exe" '"mtp:/Galaxy de David"' -PassThru; Start-Sleep 8
Foto
Set-Content "$t\.orden" ''; Start-Sleep 6
Foto
Ir 'mtp:/Galaxy de David/Almacenamiento interno/DCIM/Camera'; Pulsar '^1' 3
Foto
Pulsar '^a'; Pulsar '^c'; Ir "$here"; Pulsar '^v' 4
Comprobar 'Copiar fotos del teléfono' ((Get-ChildItem $here -Filter *.jpg).Count -eq 6 -and (Get-FileHash "$here\IMG_3.jpg").Hash -eq (Get-FileHash "$cam\IMG_3.jpg").Hash)
# Que le de tiempo a leer otra vez la carpeta: si no, solo se elige lo que ya se veia.
Start-Sleep 4; Pulsar '^a'; Pulsar '^c'; Foto; Ir 'mtp:/Galaxy de David/Tarjeta SD'; Pulsar '^v' 4
Comprobar 'Copiar al teléfono' ((Get-ChildItem "$t\Tarjeta SD").Count -eq 7 -and (Get-Content "$t\Tarjeta SD\de aquí.txt" -Encoding utf8) -eq 'hola')
Pulsar '^a'; Pulsar '{DEL}'
Foto
Comprobar 'Borrar pregunta antes' ((Get-ChildItem "$t\Tarjeta SD").Count -eq 7)
Pulsar '{ENTER}' 3
Comprobar 'Borrar en el teléfono' ((Get-ChildItem "$t\Tarjeta SD").Count -eq 0)
Set-Content "$t\.orden" 'suelto'; Start-Sleep 5
$p.Refresh(); Comprobar 'Al desenchufarlo sigue abierto' (-not $p.HasExited -and $p.Responding)
Start-Sleep 6
Foto
$p | Stop-Process
if ($fallos) { exit 1 }
