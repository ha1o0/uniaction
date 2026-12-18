import { expect, test } from 'vitest';
import { bytes, duration, isErrorLine } from './format';
test('sizes and durations use readable units', () => { expect(bytes(1048576)).toBe('1.0 MB'); expect(duration(125000)).toBe('2m 05s'); expect(bytes(0)).toBe('0 B'); });
test('error detection excludes zero-error summaries', () => { expect(isErrorLine('error: compilation failed')).toBe(true); expect(isErrorLine('0 errors')).toBe(false); expect(isErrorLine('fatal: access denied')).toBe(true); });
