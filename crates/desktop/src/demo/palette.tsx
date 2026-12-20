import { tokens, modes } from '@hoop/sdk'

export const palette = tokens({ ink: '#1d241e', paper: '#f6f4ea', moss: '#284239' })
export const prints = modes({
  orbit: { title: 'Radial study', accent: '#fc5726', ground: '#f5ead1', ink: palette.ink },
  tide: { title: 'Waveform', accent: '#d9ff73', ground: palette.moss, ink: palette.paper },
  fold: { title: 'Soft geometry', accent: '#ff6138', ground: '#b5baff', ink: '#262448' },
})
