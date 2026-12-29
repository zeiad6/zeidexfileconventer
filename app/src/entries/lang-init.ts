/**
 * Set the document language before React paints, matching i18n.tsx's storage key and fallback.
 * Shipped as a same-origin module rather than an inline script because the Tauri CSP forbids
 * `script-src 'unsafe-inline'`, so an inline bootstrap would be blocked in the packaged app.
 */
const STORAGE_KEY = 'zeidex_lang';

let lang = 'en';
try {
  const saved = localStorage.getItem(STORAGE_KEY);
  if (saved === 'ar' || saved === 'en') lang = saved;
  else if ((navigator.language || '').toLowerCase().startsWith('ar')) lang = 'ar';
} catch {
  /* storage can be disabled in a sandboxed window */
}

document.documentElement.lang = lang;
document.documentElement.dir = lang === 'ar' ? 'rtl' : 'ltr';
