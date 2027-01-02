# Shows the desktop to the checks and moves it, with what Windows brings along.
#   window <process>    tells about the window of a process
#   computed <process>  prints for how many seconds a process has computed
#   screenshot <file>   writes the screen into a PNG file
#   press <x> <y>       presses the primary button of the mouse
#   drag <x> <y> <to x> <to y>  moves the mouse with that button down
#   type <letters>      types letters
#   escape              presses the Escape key
#   enter               presses the Enter key
#   shortcut <letter>   presses a letter with Control
#   read-clipboard      prints the text on the clipboard
#   write-clipboard <text>
#   read-picture <file>   writes the PNG on the clipboard into a file
#   write-picture <file>  puts the bytes of a file on the clipboard as a PNG
#   write-bitmap <file>   puts a picture on the clipboard as a bitmap alone
#   close <process>     asks the window of a process to close
param([string]$Action, [string]$First, [string]$Second, [string]$Third, [string]$Fourth)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public struct Bounds { public int Left, Top, Right, Bottom; }

public static class Native {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Bounds bounds);
    [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out int value, int size);
}
'@
[void][Native]::SetProcessDPIAware()
$width = [Native]::GetSystemMetrics(0)
$height = [Native]::GetSystemMetrics(1)

function Send-Key([int]$Key, [bool]$Down) {
    $release = 2
    [Native]::keybd_event($Key, 0, $(if ($Down) { 0 } else { $release }), [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 30
}

function Send-Letters([string]$Letters) {
    foreach ($letter in $Letters.ToUpperInvariant().ToCharArray()) {
        Send-Key ([int]$letter) $true
        Send-Key ([int]$letter) $false
    }
}

switch ($Action) {
    'window' {
        $process = Get-Process -Id ([int]$First)
        $window = $process.MainWindowHandle
        $interactive = [Environment]::UserInteractive
        $receives = [Native]::OpenInputDesktop(0, $false, 1) -ne [IntPtr]::Zero
        $about = "session $($process.SessionId), interactive $interactive, input desktop $receives, screen $width by $height"
        $visible = $false
        if ($window -ne [IntPtr]::Zero) {
            $bounds = New-Object Bounds
            [void][Native]::GetWindowRect($window, [ref]$bounds)
            $cloaked = 0
            $dwmCloaked = 14
            [void][Native]::DwmGetWindowAttribute($window, $dwmCloaked, [ref]$cloaked, 4)
            $visible = [Native]::IsWindowVisible($window) -and $cloaked -eq 0 -and $interactive -and $receives
            $x = [Math]::Floor(($bounds.Left + $bounds.Right) / 2)
            $y = [Math]::Floor(($bounds.Top + $bounds.Bottom) / 2)
            "center $x $y"
            $about += ", window $($bounds.Left) $($bounds.Top) to $($bounds.Right) $($bounds.Bottom), cloaked $cloaked"
        } else {
            $about += ', no window'
        }
        "visible $(if ($visible) { 'yes' } else { 'no' })"
        "about $about"
    }
    'screenshot' {
        Add-Type -AssemblyName System.Drawing
        $bitmap = New-Object System.Drawing.Bitmap $width, $height
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
        $bitmap.Save($First, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    'press' {
        if (-not [Native]::SetCursorPos([int]$First, [int]$Second)) { throw 'the pointer does not move' }
        Start-Sleep -Milliseconds 200
        $down = 2
        $up = 4
        [Native]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 50
        [Native]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
    }
    'drag' {
        $from = [int]$First, [int]$Second
        $to = [int]$Third, [int]$Fourth
        $down = 2
        $up = 4
        [void][Native]::SetCursorPos($from[0], $from[1])
        Start-Sleep -Milliseconds 200
        [Native]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
        $steps = 40
        foreach ($step in 1..$steps) {
            $x = $from[0] + [Math]::Round(($to[0] - $from[0]) * $step / $steps)
            $y = $from[1] + [Math]::Round(($to[1] - $from[1]) * $step / $steps)
            [void][Native]::SetCursorPos($x, $y)
            Start-Sleep -Milliseconds 30
        }
        Start-Sleep -Milliseconds 300
        [Native]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
    }
    'type' { Send-Letters $First }
    'escape' {
        $escape = 0x1B
        Send-Key $escape $true
        Send-Key $escape $false
    }
    'enter' {
        $enter = 0x0D
        Send-Key $enter $true
        Send-Key $enter $false
    }
    'shortcut' {
        $control = 0x11
        Send-Key $control $true
        Send-Letters $First
        Send-Key $control $false
    }
    'read-clipboard' { Get-Clipboard -Raw }
    'write-clipboard' { Set-Clipboard -Value $First }
    'read-picture' {
        Add-Type -AssemblyName System.Windows.Forms
        $png = [System.Windows.Forms.Clipboard]::GetData('PNG')
        if ($null -eq $png) { throw 'the clipboard has no PNG' }
        [System.IO.File]::WriteAllBytes($First, $png.ToArray())
    }
    'write-picture' {
        Add-Type -AssemblyName System.Windows.Forms
        $png = New-Object System.IO.MemoryStream (, [System.IO.File]::ReadAllBytes($First))
        $data = New-Object System.Windows.Forms.DataObject
        $data.SetData('PNG', $false, $png)
        [System.Windows.Forms.Clipboard]::SetDataObject($data, $true)
    }
    'write-bitmap' {
        Add-Type -AssemblyName System.Drawing, System.Windows.Forms
        $bitmap = New-Object System.Drawing.Bitmap $First
        [System.Windows.Forms.Clipboard]::SetImage($bitmap)
    }
    'computed' {
        $seconds = (Get-Process -Id ([int]$First)).TotalProcessorTime.TotalSeconds
        $seconds.ToString([Globalization.CultureInfo]::InvariantCulture)
    }
    'close' {
        if (-not (Get-Process -Id ([int]$First)).CloseMainWindow()) { throw 'no window took the request' }
    }
    default { throw "no action '$Action'" }
}
