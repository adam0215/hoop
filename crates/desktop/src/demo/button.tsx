import { component } from '@hoop/sdk'
import { palette } from '@/tokens/palette'

export const Action = component({radius: 30, ink: palette.paper, paper: palette.ink, active: false, onClick: () => {}},
  ({radius, ink, paper, active, onClick, children}) =>
    <button className="flex items-center justify-between font-medium w-full py-3 px-4 text-xs cursor-pointer hover:opacity-80 transition-opacity"
      style={{borderRadius: radius, background: active ? '#d9ff73' : paper, color: active ? paper : ink}} onClick={onClick}>
      {children}<b className="text-sm leading-4">{active ? '✓' : '＋'}</b>
    </button>)
