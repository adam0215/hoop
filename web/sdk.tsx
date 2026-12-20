import { createElement, type ComponentType, type PropsWithChildren } from 'react'

// Infer writable primitive types for component defaults derived from tokens.
// Callers can still opt into literal unions with an explicit type or "as const".
export function tokens<T extends object>(values: T): Readonly<T> {
  return Object.freeze(values)
}

export function modes<T extends object>(values: T): Readonly<T> {
  return Object.freeze(values)
}

export const frame = <P extends object,>(view: ComponentType<P>) => view
export const asset = (url: string): string => url

export type Instance<P extends object> = PropsWithChildren<Partial<P>> & {
  instanceId?: string
  overrides?: Partial<P>
}

// Infer the props from the defaults. The view always receives the merged values,
// while callers can omit any prop or pin just a subset of them on one instance.
export function component<P extends object>(
  defaults: P,
  View: ComponentType<PropsWithChildren<NoInfer<P>>>,
) {
  return function Instance({ instanceId, overrides, ...props }: Instance<P>) {
    return createElement(View, { ...defaults, ...props, ...overrides })
  }
}
