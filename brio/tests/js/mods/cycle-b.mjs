import * as A from './cycle-a.mjs';
import { a, early } from './cycle-a.mjs';
const tried = f => { try { return String(f()); } catch (e) { return e.constructor.name; } };
export const fromB = [tried(() => A.a), tried(() => a), tried(() => early()), tried(() => Object.keys(A)), tried(() => 'a' in A), tried(() => Reflect.deleteProperty(A, 'a')), Reflect.ownKeys(A).filter(k => typeof k === 'string').join()].join('; ');
export function seeA() { return a; }
