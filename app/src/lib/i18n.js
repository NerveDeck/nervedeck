/**
 * i18n — locale loader.
 *
 * Locale bundles live in app/src/locales and are registered here so the rest
 * of the app can reference a stable locale catalog instead of a single export.
 */
import en from "@/locales/en";

export const LOCALES = [
  {
    id: "en",
    label: "English",
    strings: en,
  },
];

export const DEFAULT_LOCALE = LOCALES[0]?.id ?? "en";

const localeMap = new Map(LOCALES.map((locale) => [locale.id, locale]));
let currentLocaleId = DEFAULT_LOCALE;

const normalizeLocale = (localeId) => (
  localeMap.has(localeId) ? localeId : DEFAULT_LOCALE
);

const getActiveStrings = () => (
  localeMap.get(currentLocaleId)?.strings ?? localeMap.get(DEFAULT_LOCALE)?.strings ?? {}
);

export const applyLocale = (localeId) => {
  currentLocaleId = normalizeLocale(localeId);
  return currentLocaleId;
};

export const getCurrentLocaleId = () => currentLocaleId;

export const strings = new Proxy({}, {
  get(_target, prop) {
    return getActiveStrings()?.[prop];
  },
});
