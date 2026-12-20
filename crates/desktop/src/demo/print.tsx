import { useState } from 'react'
import { Action } from '@/components/Action'
import { prints, palette } from '@/tokens/palette'

const edition = 'EDITION' as keyof typeof prints
const print = prints[edition]
const index = Object.keys(prints).indexOf(edition) + 1
const version = Number('ITERATION')
function Artwork() {
  const count = version === 1 ? 6 : version === 2 ? 10 : 18
  return <section className="relative overflow-hidden h-[192px] min-[440px]:h-[352px] p-3" style={{background:print.ground,color:print.ink}}>
    <div className="flex justify-between text-[9px] uppercase tracking-[.13em]"><span>Étude № 0{index}</span><span>2026</span></div>
    <div className="absolute inset-0 grid place-items-center">
      {Array.from({ length:count },(_,i)=> {
        const t=i/(count-1)
        const transform=edition==='orbit' ? 'rotate('+t*166+'deg)' :
          edition==='tide' ? 'translate('+(t*55-27)+'%,'+ (Math.sin(t*5)*17)+'%) rotate('+(t*75-38)+'deg)' :
          'scale('+(1-t*.87)+') rotate('+(t*38-19)+'deg)'
        return <div key={i} className="absolute" style={{
          width:edition==='fold'? '56%':edition==='orbit'?'26%':'48%', height:'69%',
          border: (edition==='fold'? 5:2)+'px solid '+(t>.7?print.ink:print.accent),
          borderRadius:edition==='fold'? '25%':edition==='tide'?'40% 60% 65% 35%':'50%',
          transform}} />
      })}
    </div>
  </section>
}

export default function Print() {
  const [added,setAdded]=useState(false)
  const [size,setSize]=useState('A3')
  return <main className="min-h-screen p-4" style={{background:palette.paper,color:palette.ink}}>
    <header className="flex items-baseline justify-between mb-3">
      <strong className="text-xl leading-5 tracking-[-.05em]">Forma.</strong>
      <span className="text-[11px]">Bag ({Number(added)})</span>
    </header>
    <article className="grid gap-4 min-[440px]:grid-cols-2 min-[600px]:grid-cols-[3fr_2fr]">
      <Artwork />
      <section className="min-[440px]:pt-3">
        <h1 className="font-serif text-[26px] tracking-[-.035em] leading-7">{print.title}</h1>
        <p className="text-[11px] opacity-60 mt-1 mb-3">Limited edition · No. 0{index} of 50</p>
        <Action instanceId="order" LOCAL active={added} onClick={()=>setAdded(!added)}>
          {added ? 'Added to bag' : 'Add to bag  ·  €'+ (size==='A3'?48:72)}
        </Action>
        <div className="mt-6 border-t border-black/15 pt-4">
          <div className="flex justify-between text-xs items-center">Paper size
            <div className="flex gap-2">{['A3','A2'].map(s=>
              <button key={s} onClick={()=>setSize(s)} className="border rounded-md px-2 py-1 cursor-pointer"
                style={{borderColor:size===s?palette.ink:'#d9d9cf'}}>{s}</button>)}</div>
          </div>
          <h2 className="font-serif text-[19px] mt-5 mb-2">About the print</h2>
          <p className="text-xs leading-5 opacity-70">A study of rhythm and repetition. Printed in small batches on 250 gsm cotton paper in our Stockholm studio.</p>
          <p className="text-xs mt-4 mb-6">Signed and numbered by hand.</p>
        </div>
      </section>
    </article>
  </main>
}
