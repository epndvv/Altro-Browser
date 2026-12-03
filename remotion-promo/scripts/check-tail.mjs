import fs from 'node:fs';
const b=fs.readFileSync('public/audio/soundtrack.wav');
const ch=b.readUInt16LE(22), sr=b.readUInt32LE(24);
const data=b.subarray(44);
const n=data.length/4;
const win=Math.round(sr*0.05);
for(let start=n-win*6; start<n; start+=win){
  let sum=0,c=0,peak=0;
  for(let i=start;i<Math.min(n,start+win);i++){
    const v=data.readInt16LE(i*4)/32768; const r=data.readInt16LE(i*4+2)/32768;
    sum+=v*v+r*r;c+=2;peak=Math.max(peak,Math.abs(v),Math.abs(r));
  }
  console.log(`${(start/sr).toFixed(2)}s rms=${(20*Math.log10(Math.sqrt(sum/c)+1e-9)).toFixed(1)} peak=${peak.toFixed(3)}`);
}
