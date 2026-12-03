/**
 * Layout entry point. The data model (types, defaults, sanitizing,
 * geometry) lives in `./layout/model`; the zustand store and its
 * persistence live in `./layout/store`. Re-exported here so existing
 * imports keep working.
 */
export * from "./layout/model";
export { flushLayout, useLayout } from "./layout/store";
