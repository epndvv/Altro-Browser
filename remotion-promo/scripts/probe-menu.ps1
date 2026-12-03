Add-Type -AssemblyName System.Drawing
$dir = Join-Path (Get-Location) 'out\check'
$img=[System.Drawing.Bitmap]::FromFile((Get-ChildItem $dir -Filter '36-pin-menu*.png' | Select-Object -First 1).FullName)
$count=0;$minX=9999;$maxX=-1;$minY=9999;$maxY=-1
for($y=50;$y -lt 600;$y+=1){ for($x=330;$x -lt 700;$x+=1){
  $c=$img.GetPixel($x,$y);$br=($c.R+$c.G+$c.B)/3
  if($br -gt 120){$count++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}}
}}
"menuText>120 count=$count box=$minX,$minY-$maxX,$maxY"
$surf=0
for($y=60;$y -lt 560;$y+=3){ for($x=360;$x -lt 660;$x+=3){
  $c=$img.GetPixel($x,$y)
  if([Math]::Abs($c.R-32) -le 8 -and [Math]::Abs($c.G-33) -le 8 -and [Math]::Abs($c.B-36) -le 8){$surf++}
}}
"menuSurface=$surf"
"pt(500,80)=($($img.GetPixel(500,80).R),$($img.GetPixel(500,80).G),$($img.GetPixel(500,80).B)) pt(400,300)=($($img.GetPixel(400,300).R),$($img.GetPixel(400,300).G),$($img.GetPixel(400,300).B))"
$img.Dispose()
