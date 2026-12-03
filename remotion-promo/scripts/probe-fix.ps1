Add-Type -AssemblyName System.Drawing
$dir = Join-Path (Get-Location) 'out\check'
function Img($name){ $f=Get-ChildItem $dir -Filter "$name*.png" | Select-Object -First 1; if(-not $f){throw "missing $name"}; return [System.Drawing.Bitmap]::FromFile($f.FullName) }
function Gold($img,$x0,$y0,$x1,$y1){
  $count=0;$minX=9999;$maxX=-1;$minY=9999;$maxY=-1
  for($y=$y0;$y -lt $y1;$y+=1){ for($x=$x0;$x -lt $x1;$x+=1){
    $c=$img.GetPixel($x,$y)
    if($c.R -gt 150 -and $c.G -gt 110 -and $c.G -lt 205 -and $c.B -lt 140 -and ($c.R-$c.B) -gt 70){$count++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}}
  }}
  return "gold=$count box=$minX,$minY-$maxX,$maxY"
}
function Region($img,$x0,$y0,$x1,$y1,$thr){
  $count=0;$minX=9999;$maxX=-1;$minY=9999;$maxY=-1;$maxBr=0
  for($y=$y0;$y -lt $y1;$y+=2){ for($x=$x0;$x -lt $x1;$x+=2){
    $c=$img.GetPixel($x,$y); $br=($c.R+$c.G+$c.B)/3
    if($br -gt $maxBr){$maxBr=$br}
    if($br -gt $thr){$count++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}}
  }}
  return "bright=$count box=$minX,$minY-$maxX,$maxY max=$([Math]::Round($maxBr,0))"
}
$i=Img '30-tabs-title'
"30 y20=(" + $i.GetPixel(540,20).R + "," + $i.GetPixel(540,20).G + "," + $i.GetPixel(540,20).B + ") y10=(" + $i.GetPixel(100,10).R + "," + $i.GetPixel(100,10).G + "," + $i.GetPixel(100,10).B + ")"
"30 headline " + (Region $i 90 430 990 680 205)
$i.Dispose()
$i=Img '34-tabs-grow'
"34 stripPts y10=(" + $i.GetPixel(540,10).R + "," + $i.GetPixel(540,10).G + "," + $i.GetPixel(540,10).B + ") y60=(" + $i.GetPixel(540,60).R + "," + $i.GetPixel(540,60).G + "," + $i.GetPixel(540,60).B + ")"
$i.Dispose()
$i=Img '35-pin-title'
"35 goldHead " + (Gold $i 90 1150 990 1420)
"35 pagePoint y1000=(" + $i.GetPixel(540,1000).R + "," + $i.GetPixel(540,1000).G + "," + $i.GetPixel(540,1000).B + ")"
$i.Dispose()
$i=Img '36-pin-menu'
"36 menuText " + (Region $i 300 40 750 620 190)
"36 goldHead " + (Gold $i 90 1150 990 1420)
$i.Dispose()
$i=Img '37-pin-done'
"37 goldRing " + (Gold $i 0 0 200 120)
$i.Dispose()
$i=Img '38-pin-shimmer'
"38 goldRing " + (Gold $i 0 0 200 120)
$i.Dispose()
