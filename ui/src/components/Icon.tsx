import type { JSX } from 'solid-js';
import { Dynamic } from 'solid-js/web';
import * as L from 'lucide-solid';

export type IconName = keyof typeof L;

/** Lucide icon (ISC) by name. */
export function Icon(props: {
  name: IconName;
  size?: number | undefined;
  class?: string | undefined;
  style?: JSX.CSSProperties | undefined;
}): JSX.Element {
  return (
    <Dynamic
      component={
        L[props.name] as unknown as (p: {
          size: number;
          'stroke-width': number;
          class?: string | undefined;
          style?: JSX.CSSProperties | undefined;
        }) => JSX.Element
      }
      size={props.size ?? 16}
      stroke-width={1.75}
      class={props.class}
      style={props.style}
    />
  );
}
