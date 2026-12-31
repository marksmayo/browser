globalThis.order.push('slow starts');
await new Promise(ok => Promise.resolve().then(ok));
globalThis.order.push('slow ends');
export const v = 'slow';
