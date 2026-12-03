Add-Type -AssemblyName System.Drawing
$a=[System.Drawing.Bitmap]::FromFile((Resolve-Path 'out\verify\final-frame-719.png'))
$b=[System.Drawing.Bitmap]::FromFile((Resolve-Path 'out\check\51-outro-final-719.png'))
"a=$($a.Width)x$($a.Height) b=$($b.Width)x$($b.Height)"
$sum=0;$n=0;$max=0
for($y=0;$y -lt 1920;$y+=8){ for($x=0;$x -lt 1080;$x+=8){
  $p=$a.GetPixel($x,$y);$q=$b.GetPixel($x,$y)
  $d=([Math]::Abs($p.R-$q.R)+[Math]::Abs($p.G-$q.G)+[Math]::Abs($p.B-$q.B))/3
  $sum+=$d;$n++; if($d -gt $max){$max=$d}
}}
"meanAbsDiff=$([Math]::Round($sum/$n,2)) maxDiff=$([Math]::Round($max,0))"
$a.Dispose();$b.Dispose()
