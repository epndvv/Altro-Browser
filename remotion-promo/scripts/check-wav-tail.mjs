import fs from 'node:fs';
const file=process.argv[2] ?? 'out/verify/render-audio.wav';
const b=fs.readFileSync(file);
const ch=b.readUInt16LE(22), sr=b.readUInt32LE(24);
let off=12, data=null;
while(off+8<=b.length){const id=b.toString('ascii',off,off+4);const size=b.readUInt32LE(off+4);if(id==='data')data=b.subarray(off+8,off+8+size);off+=8+size+(size%2);}
const n=data.length/(2*ch);
const win=Math.round(sr*0.05);
for(let start=n-win*5; start<n; start+=win){
  let sum=0,c=0,peak=0;
  for(let i=start;i<Math.min(n,start+win);i++){
    for(let k=0;k<ch;k++){const v=data.readInt16LE((i*ch+k)*2)/32768;sum+=v*v;c++;peak=Math.max(peak,Math.abs(v));}
  }
  console.log(`${(start/sr).toFixed(2)}s rms=${(20*Math.log10(Math.sqrt(sum/c)+1e-9)).toFixed(1)} peak=${peak.toFixed(3)}`);
}
