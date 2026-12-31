import { v } from './slow.mjs';
import './quick.mjs';
globalThis.order.push('after ' + v);
