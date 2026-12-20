import { createElement, type ComponentType, type ReactNode } from 'react'

export const tokens = <const T extends object,>(values: T) => Object.freeze(values)
export const modes = tokens
export const frame = <P extends object,>(view: ComponentType<P>) => view
export const asset = (url: string) => url
export type Instance<P> = {
  instanceId?: string
  overrides?: Partial<P>
  children?: ReactNode
} & Partial<P>

// Only explicitly overridden properties shadow the current main defaults.
export function component<P extends object>(defaults: P, View: ComponentType<P & { children?: ReactNode }>) {
  return function Instance({ instanceId, overrides, ...props }: Instance<P>) {
    return createElement(View, { ...defaults, ...props, ...overrides } as P & { children?: ReactNode })
  }
}
