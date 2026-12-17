# Convert the supplied logo into Windows icon formats; the source PNG is unchanged.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$taskAssets = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets'
$taskSource = [Drawing.Image]::FromFile((Join-Path $taskAssets 'logo.png'))
try {
    $taskImages = foreach ($taskSize in 16,24,32,48,64,128,256) {
        $taskBitmap = [Drawing.Bitmap]::new($taskSize,$taskSize,[Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $taskGraphics = [Drawing.Graphics]::FromImage($taskBitmap)
        $taskStream = [IO.MemoryStream]::new()
        try {
            $taskGraphics.Clear([Drawing.Color]::Transparent)
            $taskGraphics.CompositingMode = [Drawing.Drawing2D.CompositingMode]::SourceCopy
            $taskGraphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $taskGraphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $taskScale = [Math]::Min($taskSize/$taskSource.Width,$taskSize/$taskSource.Height)
            $taskWidth = [int][Math]::Round($taskSource.Width*$taskScale)
            $taskHeight = [int][Math]::Round($taskSource.Height*$taskScale)
            $taskRect = [Drawing.Rectangle]::new([int](($taskSize-$taskWidth)/2),[int](($taskSize-$taskHeight)/2),$taskWidth,$taskHeight)
            $taskGraphics.DrawImage($taskSource,$taskRect,0,0,$taskSource.Width,$taskSource.Height,[Drawing.GraphicsUnit]::Pixel)
            $taskBitmap.Save($taskStream,[Drawing.Imaging.ImageFormat]::Png)
            [pscustomobject]@{Size=$taskSize;Data=$taskStream.ToArray()}
        } finally {
            $taskStream.Dispose()
            $taskGraphics.Dispose()
            $taskBitmap.Dispose()
        }
    }
    $taskIco = [IO.MemoryStream]::new()
    $taskWriter = [IO.BinaryWriter]::new($taskIco)
    try {
        $taskWriter.Write([uint16]0)
        $taskWriter.Write([uint16]1)
        $taskWriter.Write([uint16]$taskImages.Count)
        $taskOffset = 6 + 16*$taskImages.Count
        foreach ($taskImage in $taskImages) {
            $taskDimension = if ($taskImage.Size -eq 256) { 0 } else { $taskImage.Size }
            $taskWriter.Write([byte]$taskDimension)
            $taskWriter.Write([byte]$taskDimension)
            $taskWriter.Write([uint16]0)
            $taskWriter.Write([uint16]1)
            $taskWriter.Write([uint16]32)
            $taskWriter.Write([uint32]$taskImage.Data.Length)
            $taskWriter.Write([uint32]$taskOffset)
            $taskOffset += $taskImage.Data.Length
        }
        foreach ($taskImage in $taskImages) { $taskWriter.Write([byte[]]$taskImage.Data) }
        [IO.File]::WriteAllBytes((Join-Path $taskAssets 'app.ico'),$taskIco.ToArray())
        [IO.File]::WriteAllBytes((Join-Path $taskAssets 'icon-64.png'),($taskImages | Where-Object Size -eq 64).Data)
    } finally {
        $taskWriter.Dispose()
        $taskIco.Dispose()
    }
} finally { $taskSource.Dispose() }
Write-Output 'Iconos generados en assets (16, 24, 32, 48, 64, 128 y 256 px).'
