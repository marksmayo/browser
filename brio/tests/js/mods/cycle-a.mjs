// Needs cycle-b, which needs this: so cycle-b runs first, before anything here has a value.
import { fromB, seeA } from './cycle-b.mjs';
import * as B from './cycle-b.mjs';
export let a = 'a ready';
export function early() { return 'hoisted'; }
export const sawEarly = fromB;
export { seeA, B };
