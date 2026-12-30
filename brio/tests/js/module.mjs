import def, { live, bump as again } from './other.mjs';
import * as ns from './other.mjs';
import data from './data.json' with { type: 'json' };
again();
if (live !== 2) throw new Error('a binding that is not live');
if (!import.meta.url.endsWith('module.mjs') || !import.meta.resolve('./other.mjs').endsWith('other.mjs')) throw new Error('import.meta');
await null;
export { def as default, live, again, ns, data };
