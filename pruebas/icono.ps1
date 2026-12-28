# El progreso en el icono de la barra de tareas, con la ventana minimizada: mientras copia, al acabar, y si queda algo por decidir.
$ErrorActionPreference = 'Stop'
$dir = "$(New-Item -ItemType Directory -Force 'C:\prueba-icono')"; Copy-Item target\release\docfiles.exe $dir; New-Item -ItemType File -Force "$dir\portable.flag" | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class V {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
[V]::SetProcessDPIAware() | Out-Null
$fallos = 0; $s = [System.Windows.Forms.Screen]::PrimaryScreen; $alto = $s.Bounds.Height - $s.WorkingArea.Height
# La barra de tareas sola ocupa poco: va al registro cada vez que cambia algo. `-todo`: la pantalla entera.
function Foto($que, [switch]$todo) {
  $y = if ($todo) { 0 } else { $s.WorkingArea.Height }
  $i = New-Object System.Drawing.Bitmap $s.Bounds.Width, ($s.Bounds.Height - $y); [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, $y, 0, 0, $i.Size)
  $m = New-Object IO.MemoryStream; $i.Save($m, [System.Drawing.Imaging.ImageFormat]::Png)
  "PANTALLA $([Convert]::ToBase64String($m.ToArray()))"; "Captura: $que"
}
function Comprobar($que, $bien) { if ($bien) { "OK    $que" } else { "FALLO $que"; $script:fallos++; Foto $que -todo } }
# Solo el trozo de los iconos de los programas, a la derecha del buscador y a la izquierda del reloj.
function Barra {
  $x0 = 510; $i = New-Object System.Drawing.Bitmap ($s.Bounds.Width - 240 - $x0), $alto; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($x0, $s.WorkingArea.Height, 0, 0, $i.Size)
  $i
}
function Cambia($a, $b) { $n = 0; for ($y = 0; $y -lt $a.Height; $y++) { for ($x = 0; $x -lt $a.Width; $x++) { $c = $a.GetPixel($x, $y); $d = $b.GetPixel($x, $y); if ([math]::Abs($c.R - $d.R) + [math]::Abs($c.G - $d.G) + [math]::Abs($c.B - $d.B) -gt 60) { $n++ } } }; $n }
$gr = "$(New-Item -ItemType Directory -Force 'C:\icono\grande')"; $gd = "$(New-Item -ItemType Directory -Force 'C:\icono\aqui')"
$trozo = New-Object byte[] (64MB); (New-Object Random 1).NextBytes($trozo)
1..3 | ForEach-Object { $w = [IO.File]::Create("$gr\grande $_.bin"); 1..24 | ForEach-Object { $w.Write($trozo, 0, $trozo.Length) }; $w.Close() }
$env:DOCFILES_AVISO = '1'; $p = Start-Process "$dir\docfiles.exe" $gr -PassThru; Start-Sleep 6; $p.Refresh(); $h = $p.MainWindowHandle
function Teclas($t) { [V]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 1500 }
function Pega { [V]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep -Milliseconds 700; [V]::ShowWindow($h, 6) | Out-Null }
function Estado($que) { $p.Refresh(); "$que`: responde $($p.Responding), delante $([V]::GetForegroundWindow() -eq $h), ventana $($p.MainWindowHandle -eq $h) «$($p.MainWindowTitle)»" }

Teclas '^a'; Teclas '^c'; Teclas '^l'; Teclas "$gd{ENTER}"
# Minimizada y quieta, para comparar.
[V]::ShowWindow($h, 6) | Out-Null; Start-Sleep 2; $cero = Barra; Foto 'minimizada, sin hacer nada'; 
# Lo mismo que luego, pero sin haber copiado nada: lo que cambie aqui es de Windows.
[V]::ShowWindow($h, 9) | Out-Null; [V]::SetForegroundWindow($h) | Out-Null; Start-Sleep 2; Foto 'control: de vuelta'
[V]::ShowWindow($h, 6) | Out-Null; Start-Sleep 2; Foto "control: minimizada otra vez, cambian $(Cambia $cero (Barra)) puntos"
[V]::ShowWindow($h, 9) | Out-Null; Start-Sleep 1
Pega; $reloj = [Diagnostics.Stopwatch]::StartNew(); $mas = 0; $fotos = 0
while ($reloj.Elapsed.TotalSeconds -lt 120) {
  Start-Sleep -Milliseconds 500; $hechos = @(Get-ChildItem $gd -Filter 'grande ?.bin').Count
  if ($hechos -eq 3) { break }
  $n = Cambia $cero (Barra); if ($n -gt $mas + 10 -and $fotos -lt 5) { $mas = $n; $fotos++; Foto "copiando, $hechos hechos, cambian $n puntos" } elseif ($n -gt $mas) { $mas = $n }
}
"Copiado en $([int]$reloj.Elapsed.TotalSeconds) s"; 1..8 | ForEach-Object { Start-Sleep 1; Foto "acabado hace $_ s" }
$n = Cambia $cero (Barra)
Comprobar 'El icono enseña el progreso' ($mas -gt 20)
Comprobar 'Avisa al acabar' ($n -gt 500)
Estado 'Acabado'
[V]::ShowWindow($h, 9) | Out-Null; [V]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; Foto 'de vuelta hace 1 s'; Start-Sleep 2; Foto 'de vuelta hace 3 s'; Estado 'De vuelta'
[V]::ShowWindow($h, 6) | Out-Null; Start-Sleep 2; $n = Cambia $cero (Barra); Foto "de vuelta y minimizada, cambian $n puntos"
Comprobar 'Al volver, se quita' ($n -lt 20)
# Uno nuevo y dos repetidos, que se quedan por decidir.
[V]::ShowWindow($h, 9) | Out-Null; Start-Sleep 1; Remove-Item "$gd\grande 1.bin"; Start-Sleep 1; Pega
$reloj.Restart(); while ($reloj.Elapsed.TotalSeconds -lt 60 -and -not (Test-Path "$gd\grande 1.bin")) { Start-Sleep -Milliseconds 300 }; Start-Sleep 3
$n = Cambia $cero (Barra); Foto "algo por decidir, cambian $n puntos"
Comprobar 'Avisa de que hay algo por decidir' ($n -gt 20)
[V]::ShowWindow($h, 9) | Out-Null; [V]::SetForegroundWindow($h) | Out-Null; Start-Sleep 2; Estado 'De vuelta'; Foto 'la pregunta' -todo
"Cerrar: $($p.CloseMainWindow())"; $bien = $p.WaitForExit(8000)
if (-not $bien) { Estado 'Sin cerrar' }
Comprobar 'Se cierra bien, aunque quede la pregunta' $bien
if (-not $p.HasExited) { $p.Kill() }
Remove-Item 'C:\icono' -Recurse -Force
if ($fallos) { exit 1 }
