Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class U {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, ref Q r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public struct P { public int X, Y; }
  public struct Q { public int L, T, W, H; }
  public static void Click(int x, int y) { SetCursorPos(x, y); Thread.Sleep(150); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(60); mouse_event(4,0,0,0,IntPtr.Zero); Thread.Sleep(400); }
  public static void Drag(int x, int y, int u, int v) {
    SetCursorPos(x, y); Thread.Sleep(300); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(200);
    for (int i = 1; i <= 30; i++) { SetCursorPos(x + (u-x)*i/30, y + (v-y)*i/30); mouse_event(1,0,0,0,IntPtr.Zero); Thread.Sleep(30); }
    Thread.Sleep(600);
  }
  public static void Up() { mouse_event(4,0,0,0,IntPtr.Zero); Thread.Sleep(1500); }
}
'@
[U]::SetProcessDPIAware() | Out-Null
@'
param($tipo, $sale)
Add-Type -AssemblyName System.Windows.Forms
if ($tipo -eq 'carpeta') { $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = 'PRUEBA'; $d.UseDescriptionForTitle = $true; $d.InitialDirectory = 'C:\Windows' }
else {
  $d = if ($tipo -like 'abrir*') { New-Object System.Windows.Forms.OpenFileDialog } else { New-Object System.Windows.Forms.SaveFileDialog }
  $d.Title = 'PRUEBA'; $d.InitialDirectory = 'C:\Windows'; $d.AutoUpgradeEnabled = $tipo -notlike '*antiguo'
  if ($tipo -like 'guardar*') { $d.FileName = $(if ($tipo -like '*vacio') { '' } else { 'informe.txt' }); $d.Filter = 'Texto|*.txt' }
}
$r = $d.ShowDialog()
"$r $($d.FileName)$($d.SelectedPath)" | Set-Content $sale -Encoding utf8
'@ | Set-Content "$env:TEMP\cuadro.ps1" -Encoding utf8

$a = 'C:\ensayo\otra carpeta'; New-Item -ItemType Directory -Force $a | Out-Null
foreach ($tipo in 'guardar', 'guardar-vacio', 'guardar-antiguo', 'abrir', 'carpeta') {
  foreach ($m in 'set', 'set-ret', 'set-clic', 'sel', 'sel-ret', 'sel-clic', 'char', 'char-ret', 'char-clic') {
    $sale = 'C:\ensayo\sale.txt'; Remove-Item $sale -ErrorAction SilentlyContinue
    $c = Start-Process pwsh "-NoProfile -STA -WindowStyle Hidden -File `"$env:TEMP\cuadro.ps1`" $tipo `"$sale`"" -PassThru
    $q = [IntPtr]::Zero
    for ($i = 0; $i -lt 40 -and $q -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 300; $q = [U]::FindWindow('#32770', 'PRUEBA') }
    Start-Sleep 1; [U]::SetForegroundWindow($q) | Out-Null; Start-Sleep 1
    $env:SALTO = $m
    $r = & .\target\debug\examples\salto.exe $a x
    Start-Sleep 1; $f = "$(Get-Content $sale -ErrorAction SilentlyContinue)"
    if (-not $f) { [U]::SetForegroundWindow($q) | Out-Null; Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait($(if ($tipo -eq 'abrir') { '{ESC}' } else { '{ENTER}' })); Start-Sleep 2; $f = "luego: $(Get-Content $sale -ErrorAction SilentlyContinue)" }
    "$tipo | $m | $r | $f"
    $c | Stop-Process -Force -ErrorAction SilentlyContinue
  }
}
