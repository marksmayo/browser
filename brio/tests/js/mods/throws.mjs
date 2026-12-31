globalThis.throwsRuns = (globalThis.throwsRuns || 0) + 1;
throw new RangeError('thrown while loading');
