Add-Type -AssemblyName System.Drawing
$dir = Join-Path (Get-Location) 'out\check'
$targets = @('30-tabs-title','31-tab-add-1','33-tab-add-6','34-tabs-grow','35-pin-title','36-pin-menu','37-pin-done','39-palette-keycaps','41-palette-open','42-palette-typed','43-palette-enter','45-light-reveal','46-light-hold','48-outro-icon','49-outro-letters','50-outro-full','51-outro-final')
function Near($c,$r,$g,$b,$t){ ([Math]::Abs($c.R-$r) -le $t -and [Math]::Abs($c.G-$g) -le $t -and [Math]::Abs($c.B-$b) -le $t) }
foreach($t in $targets){
  $f = Get-ChildItem $dir -Filter "$t*.png" | Select-Object -First 1
  if(-not $f){ "$t MISSING"; continue }
  $img=[System.Drawing.Bitmap]::FromFile($f.FullName)
  $sum=0;$n=0;$white=0;$wMinX=9999;$wMaxX=-1;$wMinY=9999;$wMaxY=-1;$darkS=0
  for($y=0;$y -lt 1920;$y+=6){ for($x=0;$x -lt 1080;$x+=6){
    $c=$img.GetPixel($x,$y); $br=($c.R+$c.G+$c.B)/3; $sum+=$br;$n++
    if($br -gt 205){$white++; if($x -lt $wMinX){$wMinX=$x}; if($x -gt $wMaxX){$wMaxX=$x}; if($y -lt $wMinY){$wMinY=$y}; if($y -gt $wMaxY){$wMaxY=$y}}
    if(Near $c 32 33 36 5){$darkS++}
  }}
  $p1=$img.GetPixel(540,120);$p2=$img.GetPixel(540,960);$p3=$img.GetPixel(540,1800)
  "$t avg=$([Math]::Round($sum/$n,1)) white=$white box=$wMinX,$wMinY-$wMaxX,$wMaxY surface=$darkS pts=($($p1.R),$($p1.G),$($p1.B))/($($p2.R),$($p2.G),$($p2.B))/($($p3.R),$($p3.G),$($p3.B))"
  $img.Dispose()
}
