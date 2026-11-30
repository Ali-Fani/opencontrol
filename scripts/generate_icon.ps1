$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing

$Root = Split-Path -Parent $PSScriptRoot
$AssetsDir = Join-Path $Root "assets"
$PngOut = Join-Path $AssetsDir "opencontrol_icon.png"
$IcoOut = Join-Path $Root "ui\windows\runner\resources\app_icon.ico"

if (-not (Test-Path $AssetsDir)) {
    New-Item -ItemType Directory -Force -Path $AssetsDir | Out-Null
}

function New-RoundedRectPath {
    param([float]$X, [float]$Y, [float]$W, [float]$H, [float]$R)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $R * 2.0
    $path.AddArc($X, $Y, $d, $d, 180, 90)
    $path.AddArc($X + $W - $d, $Y, $d, $d, 270, 90)
    $path.AddArc($X + $W - $d, $Y + $H - $d, $d, $d, 0, 90)
    $path.AddArc($X, $Y + $H - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function Render-IconBitmap {
    param([int]$Size)
    $bmp = New-Object System.Drawing.Bitmap($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    $pad = [float]($Size * 0.04)
    $box = [float]($Size - $pad * 2.0)
    $radius = [float]($box * 0.24)
    $bgPath = New-RoundedRectPath -X $pad -Y $pad -W $box -H $box -R $radius

    # Dark slate-indigo gradient squircle
    $cTop = [System.Drawing.Color]::FromArgb(255, 22, 27, 46)
    $cBot = [System.Drawing.Color]::FromArgb(255, 11, 14, 23)
    $p1 = New-Object System.Drawing.PointF($pad, $pad)
    $p2X = [float]($pad + $box)
    $p2Y = [float]($pad + $box)
    $p2 = New-Object System.Drawing.PointF($p2X, $p2Y)
    $bgBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($p1, $p2, $cTop, $cBot)
    $g.FillPath($bgBrush, $bgPath)

    # Subtle indigo border
    $borderPen = New-Object System.Drawing.Pen(
        [System.Drawing.Color]::FromArgb(145, 124, 131, 255),
        [Math]::Max(1.0, [float]($Size * 0.032))
    )
    $g.DrawPath($borderPen, $bgPath)

    # Open C-ring aperture (280 degrees, open on right)
    $cx = [float]($Size / 2.0)
    $cy = [float]($Size / 2.0)
    $r = [float]($Size * 0.27)
    $stroke = [Math]::Max(1.8, [float]($Size * 0.095))

    $cRingA = [System.Drawing.Color]::FromArgb(255, 180, 192, 255)
    $cRingB = [System.Drawing.Color]::FromArgb(255, 124, 131, 255)
    $rx = [float]($cx - $r)
    $ry = [float]($cy - $r)
    $rw = [float]($r * 2.0)
    $ringRect = New-Object System.Drawing.RectangleF($rx, $ry, $rw, $rw)
    $rp1 = New-Object System.Drawing.PointF($rx, $ry)
    $rp2 = New-Object System.Drawing.PointF([float]($cx + $r), [float]($cy + $r))
    $ringBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rp1, $rp2, $cRingA, $cRingB)
    $ringPen = New-Object System.Drawing.Pen($ringBrush, $stroke)
    $ringPen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $ringPen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $g.DrawArc($ringPen, $ringRect, 40.0, 280.0)

    # Horizontal control bar extending into open right notch
    $barPen = New-Object System.Drawing.Pen($cRingB, [float]($stroke * 0.85))
    $barPen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $barPen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $g.DrawLine($barPen, ($cx + $stroke * 0.85), $cy, ($cx + $r + $stroke * 0.35), $cy)

    # Central telemetry core dot
    $coreR = [float]($stroke * 0.75)
    $coreBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 224, 231, 255))
    $g.FillEllipse($coreBrush, ($cx - $coreR), ($cy - $coreR), ($coreR * 2.0), ($coreR * 2.0))

    $coreBrush.Dispose()
    $barPen.Dispose()
    $ringPen.Dispose()
    $ringBrush.Dispose()
    $borderPen.Dispose()
    $bgBrush.Dispose()
    $bgPath.Dispose()
    $g.Dispose()
    return $bmp
}

$sizes = @(16, 24, 32, 48, 64, 128, 256)
$pngBytesList = @()

foreach ($s in $sizes) {
    $bmp = Render-IconBitmap -Size $s
    if ($s -eq 256) {
        $bmp.Save($PngOut, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngBytesList += ,($ms.ToArray())
    $ms.Dispose()
    $bmp.Dispose()
}

# Write multi-resolution PNG-in-ICO
$fs = [System.IO.File]::Open($IcoOut, [System.IO.FileMode]::Create)
$bw = New-Object System.IO.BinaryWriter($fs)

# ICONDIR header: reserved(2)=0, type(2)=1, count(2)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$sizes.Count)

$offset = 6 + (16 * $sizes.Count)
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]
    $bytes = $pngBytesList[$i]
    $dimByte = if ($s -ge 256) { [byte]0 } else { [byte]$s }
    $bw.Write($dimByte)            # bWidth
    $bw.Write($dimByte)            # bHeight
    $bw.Write([byte]0)             # bColorCount
    $bw.Write([byte]0)             # bReserved
    $bw.Write([uint16]1)           # wPlanes
    $bw.Write([uint16]32)          # wBitCount
    $bw.Write([uint32]$bytes.Length) # dwBytesInRes
    $bw.Write([uint32]$offset)     # dwImageOffset
    $offset += $bytes.Length
}

foreach ($bytes in $pngBytesList) {
    $bw.Write($bytes)
}

$bw.Flush()
$bw.Dispose()
$fs.Dispose()

Write-Host "Generated $PngOut and $IcoOut"
