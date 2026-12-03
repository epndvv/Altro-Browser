Add-Type -AssemblyName System.Drawing
$dir = Join-Path (Get-Location) 'out\check'
function Img($name){ $f=Get-ChildItem $dir -Filter "$name*.png" | Select-Object -First 1; if(-not $f){throw "missing $name"}; return [System.Drawing.Bitmap]::FromFile($f.FullName) }
function Gold($img,$x0,$y0,$x1,$y1){
  $count=0;$minX=9999;$maxX=-1;$minY=9999;$maxY=-1
  for($y=$y0;$y -lt $y1;$y+=1){ for($x=$x0;$x -lt $x1;$x+=1){
    $c=$img.GetPixel($x,$y)
    if($c.R -gt 150 -and $c.G -gt 105 -and $c.G -lt 210 -and $c.B -lt 150 -and ($c.R-$c.B) -gt 55){$count++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}}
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
function Dark($img,$x0,$y0,$x1,$y1,$thr){
  $count=0;$minX=9999;$maxX=-1;$minY=9999;$maxY=-1
  for($y=$y0;$y -lt $y1;$y+=2){ for($x=$x0;$x -lt $x1;$x+=2){
    $c=$img.GetPixel($x,$y); $br=($c.R+$c.G+$c.B)/3
    if($br -lt $thr){$count++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}}
  }}
  return "dark=$count box=$minX,$minY-$maxX,$maxY"
}
$i=Img '30-tabs-title'
"30 headline " + (Region $i 90 400 990 700 205)
$i.Dispose()
$i=Img '33-tab-add-6'
"33 stripTxt " + (Region $i 0 0 1080 60 90)
$i.Dispose()
$i=Img '34-tabs-grow'
"34 stripTxt " + (Region $i 0 0 1080 60 90)
$i.Dispose()
$i=Img '35-pin-title'
"35 headline " + (Gold $i 80 600 1000 900)
"35 stripTxt " + (Region $i 0 0 1080 60 90)
"35 bandIdle " + (Region $i 80 640 1000 860 70)
$i.Dispose()
$i=Img '36-pin-menu'
"36 headline " + (Gold $i 80 600 1000 900)
"36 menuText " + (Region $i 200 60 620 620 120)
$i.Dispose()
$i=Img '37-pin-done'
"37 headline " + (Gold $i 80 600 1000 900)
"37 bandIdle " + (Region $i 80 640 1000 860 70)
$i.Dispose()
$i=Img '38-pin-shimmer'
"38 bandIdle " + (Region $i 80 640 1000 860 70)
"38 ringGold " + (Gold $i 0 0 500 200)
$i.Dispose()
$i=Img '41-palette-open'
"41 paletteTxt " + (Region $i 100 300 980 1100 190)
$i.Dispose()
$i=Img '42-palette-typed'
"42 paletteTxt " + (Region $i 100 300 980 900 190)
$i.Dispose()
$i=Img '43-palette-enter'
"43 paletteTxt " + (Region $i 100 300 980 900 190)
$i.Dispose()
$i=Img '45-light-reveal'
"45 headlineDark " + (Dark $i 90 290 990 540 80)
$i.Dispose()
$i=Img '46-light-hold'
"46 headlineDark " + (Dark $i 90 290 990 540 80)
$i.Dispose()
$i=Img '47-light-fade'
"47 headlineDark " + (Dark $i 90 290 990 540 80)
$i.Dispose()
$i=Img '50-outro-full'
"50 letters " + (Region $i 0 820 1080 1050 205)
$i.Dispose()
$i=Img '51-outro-final'
"51 letters " + (Region $i 0 820 1080 1050 205)
$i.Dispose()
