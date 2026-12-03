Add-Type -AssemblyName System.Drawing

$dir = Join-Path (Get-Location) 'out\check'
$files = Get-ChildItem $dir -Filter '*.png' | Sort-Object Name

function Near($c, $r, $g, $b, $tol) {
  return ([Math]::Abs($c.R - $r) -le $tol -and [Math]::Abs($c.G - $g) -le $tol -and [Math]::Abs($c.B - $b) -le $tol)
}

foreach ($file in $files) {
  $img = [System.Drawing.Bitmap]::FromFile($file.FullName)

  $white = 0; $wMinX = $img.Width; $wMinY = $img.Height; $wMaxX = -1; $wMaxY = -1
  $purple = 0; $pMinX = $img.Width; $pMinY = $img.Height; $pMaxX = -1; $pMaxY = -1
  $red = 0; $rMinX = $img.Width; $rMinY = $img.Height; $rMaxX = -1; $rMaxY = -1
  $surface = 0; $sMinX = $img.Width; $sMinY = $img.Height; $sMaxX = -1; $sMaxY = -1

  for ($y = 0; $y -lt $img.Height; $y += 4) {
    for ($x = 0; $x -lt $img.Width; $x += 4) {
      $c = $img.GetPixel($x, $y)
      $bright = ($c.R + $c.G + $c.B) / 3

      if ($bright -gt 190) {
        $white++
        if ($x -lt $wMinX) {$wMinX=$x}; if ($x -gt $wMaxX) {$wMaxX=$x}
        if ($y -lt $wMinY) {$wMinY=$y}; if ($y -gt $wMaxY) {$wMaxY=$y}
      }

      $dp = [Math]::Abs($c.R-167) + [Math]::Abs($c.G-139) + [Math]::Abs($c.B-250)
      if ($dp -lt 110) {
        $purple++
        if ($x -lt $pMinX) {$pMinX=$x}; if ($x -gt $pMaxX) {$pMaxX=$x}
        if ($y -lt $pMinY) {$pMinY=$y}; if ($y -gt $pMaxY) {$pMaxY=$y}
      }

      if ($c.R -gt 150 -and $c.G -lt 90 -and $c.B -lt 90) {
        $red++
        if ($x -lt $rMinX) {$rMinX=$x}; if ($x -gt $rMaxX) {$rMaxX=$x}
        if ($y -lt $rMinY) {$rMinY=$y}; if ($y -gt $rMaxY) {$rMaxY=$y}
      }

      if (Near $c 32 33 36 6) {
        $surface++
        if ($x -lt $sMinX) {$sMinX=$x}; if ($x -gt $sMaxX) {$sMaxX=$x}
        if ($y -lt $sMinY) {$sMinY=$y}; if ($y -gt $sMaxY) {$sMaxY=$y}
      }
    }
  }

  $top1 = $img.GetPixel(540, 20)
  $top2 = $img.GetPixel(540, 60)
  $top3 = $img.GetPixel(100, 20)
  $logo = $img.GetPixel(465, 726)

  $dialogOuter = 'none'
  $dialogInner = 'none'
  $labelTitle = 0
  $labelUrl = 0
  $tileRuns = 'none'

  if ($file.Name -like '*14-dialog-full*') {
    $min = 2000; $max = -1
    for ($x = 0; $x -lt 1080; $x++) {
      $c = $img.GetPixel($x, 790)
      if ((($c.R + $c.G + $c.B) / 3) -gt 40) { if ($x -lt $min) {$min=$x}; if ($x -gt $max) {$max=$x} }
    }
    if ($max -ge $min) { $dialogOuter = "$($max - $min + 1) px ($min-$max)" }

    $min = 2000; $max = -1
    for ($x = 0; $x -lt 1080; $x++) {
      if (Near $img.GetPixel($x, 790) 32 33 36 6) { if ($x -lt $min) {$min=$x}; if ($x -gt $max) {$max=$x} }
    }
    if ($max -ge $min) { $dialogInner = "$($max - $min + 1) px ($min-$max)" }

    foreach ($y in 802..828) {
      for ($x = 106; $x -lt 974; $x += 2) {
        $c = $img.GetPixel($x, $y)
        if ((($c.R + $c.G + $c.B) / 3) -gt 100) { $labelTitle++ }
      }
    }
    foreach ($y in 936..962) {
      for ($x = 106; $x -lt 974; $x += 2) {
        $c = $img.GetPixel($x, $y)
        if ((($c.R + $c.G + $c.B) / 3) -gt 100) { $labelUrl++ }
      }
    }
  }

  if ($file.Name -like '*29-final-hold*') {
    $runs = @(); $in = $false; $start = 0
    foreach ($y in @(1040, 1350)) {
      $runs = @(); $in = $false; $start = 0
      for ($x = 0; $x -lt 1080; $x++) {
        $isSurface = Near $img.GetPixel($x, $y) 32 33 36 8
        if ($isSurface -and -not $in) { $in = $true; $start = $x }
        if (-not $isSurface -and $in) {
          $in = $false
          if ($x - $start -gt 30) { $runs += "$start-$($x-1)" }
        }
      }
      if ($in -and (1080 - $start) -gt 30) { $runs += "$start-1079" }
      $tileRuns += "y${y}:$($runs -join ',') "
    }
  }

  "$($file.Name) top=($($top1.R),$($top1.G),$($top1.B))/($($top2.R),$($top2.G),$($top2.B))/($($top3.R),$($top3.G),$($top3.B)) logo=($($logo.R),$($logo.G),$($logo.B)) white=$white purple=$purple bbox=$pMinX,$pMinY-$pMaxX,$pMaxY red=$red bbox=$rMinX,$rMinY-$rMaxX,$rMaxY surface=$surface bbox=$sMinX,$sMinY-$sMaxX,$sMaxY dialogOuter=$dialogOuter dialogInner=$dialogInner labels=$labelTitle/$labelUrl tiles=$tileRuns"

  $img.Dispose()
}
