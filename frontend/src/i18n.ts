import words from './en.json';

export type Language = 'zh' | 'en';
const dictionary: Record<string, string> = words;
export function t(zh: string, english?: string) {
  if (document.documentElement.lang !== 'en') return zh;
  const key = zh.trim();
  if (!english && !Object.hasOwn(dictionary, key) && !key.endsWith('…')) return zh;
  const translated =
    english ??
    dictionary[key] ??
    (key.endsWith('…') && dictionary[key.slice(0, -1)]
      ? dictionary[key.slice(0, -1)] + '…'
      : undefined);
  return translated ? zh.replace(key, () => translated) : zh;
}
