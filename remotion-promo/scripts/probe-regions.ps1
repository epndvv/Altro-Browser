Add-Type -AssemblyName System.Drawing
$dir = Join-Path (Get-Location) 'out\check'
function Img($name){ $f=Get-ChildItem $dir -Filter "$name*.png" | Select-Object -First 1; if(-not $f){throw "missing $name"}; return [System.Drawing.Bitmap]::FromFile($f.FullName) }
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
"30 headline   " + (Region $i 90 430 990 680 205)
"30 stripWhite " + (Region $i 0 300 1080 380 205)
$i.Dispose()
$i=Img '33-tab-add-6'
"33 headline   " + (Region $i 90 430 990 680 205)
"33 stripWhite " + (Region $i 0 300 1080 380 205)
$i.Dispose()
$i=Img '34-tabs-grow'
"34 stripWhite " + (Region $i 0 370 1080 430 205)
$i.Dispose()
$i=Img '35-pin-title'
"35 headline   " + (Region $i 90 1180 990 1400 205)
$i.Dispose()
$i=Img '36-pin-menu'
"36 menuText   " + (Region $i 200 300 700 980 190)
"36 headline   " + (Region $i 90 1180 990 1400 205)
$i.Dispose()
$i=Img '39-palette-keycaps'
"39 keycaps    " + (Region $i 250 660 800 860 120)
$i.Dispose()
$i=Img '41-palette-open'
"41 paletteTxt " + (Region $i 100 320 980 1120 190)
$i.Dispose()
$i=Img '42-palette-typed'
"42 paletteTxt " + (Region $i 100 320 980 1120 190)
$i.Dispose()
$i=Img '45-light-reveal'
"45 headline   " + (Region $i 90 300 990 540 60)
$i.Dispose()
$i=Img '46-light-hold'
"46 headline   " + (Region $i 90 300 990 540 60)
$i.Dispose()
$i=Img '50-outro-full'
"50 letters    " + (Region $i 0 820 1080 1050 205)
$i.Dispose()
$i=Img '51-outro-final'
"51 letters    " + (Region $i 0 820 1080 1050 205)
$i.Dispose()
