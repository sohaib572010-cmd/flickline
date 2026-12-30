// The label of the row around a control names the control for screen readers.
import { createContext, useContext } from 'solid-js';

export const RowLabel = createContext<() => string | undefined>(() => undefined);
export const useRowLabel = (): (() => string | undefined) => useContext(RowLabel);
