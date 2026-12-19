// Three print studies sharing one typographic grid.
const study: number = INDEX;
const [paper, ink, accent] = [
  ["#f1e9d8", "#222721", "#e9522d"],
  ["#243b32", "#eff0d0", "#cded76"],
  ["#b2b4ee", "#222040", "#ff6235"],
][study];
let mark = "";
for (let i = 0; i < 17; i++) {
  if (study === 0) {
    mark += `<ellipse cx="140" cy="210" rx="101" ry="33" fill="none" stroke="${i < 9 ? ink : accent}" stroke-width="3" transform="rotate(${i * 10} 140 210)"/>`;
  } else if (study === 1) {
    mark += `<path d="M28 ${135+i*10} C88 ${36+i*12} 184 ${350-i*10} 252 ${127+i*10}" fill="none" stroke="${accent}" stroke-width="4"/>`;
  } else {
    mark += `<rect x="${28+i*6}" y="${113+i*6}" width="${224-i*12}" height="${202-i*12}" rx="${i*3}" fill="${i%2 ? paper : i<8 ? ink : accent}"/>`;
  }
}
return `<svg xmlns="http://www.w3.org/2000/svg" width="280" height="400" font-family="sans-serif" fill="${ink}">
<rect width="280" height="400" fill="${paper}"/>
<text x="21" y="74" font-size="75" letter-spacing="-5" font-weight="bold">Forma</text>
${mark}
<path d="M26 344H254" stroke="${ink}"/>
<g font-size="9" font-weight="bold" letter-spacing="1"><text x="26" y="365">STUDIO SERIES</text>
<text x="254" y="365" text-anchor="end">N° 0${study+1}</text></g>
<text x="26" y="379" font-size="9">Stockholm   /   2026</text>
</svg>`;
