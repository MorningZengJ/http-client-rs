import type {
  ImportErrorCode,
  ImportWarningCode,
} from "./model";

/**
 * Translation keys for converter warnings/errors. Converters emit codes
 * only, so the pure import layer stays free of UI language concerns.
 */
export const WARNING_KEYS = {
  curlWarning: "import.warnings.curlWarning",
  unsupportedAuth: "import.warnings.unsupportedAuth",
  scriptsIgnored: "import.warnings.scriptsIgnored",
  multipartSkipped: "import.warnings.multipartSkipped",
  fileBodySkipped: "import.warnings.fileBodySkipped",
  binaryBodySkipped: "import.warnings.binaryBodySkipped",
  formValueAmpersand: "import.warnings.formValueAmpersand",
  bodyDirectiveConflict: "import.warnings.bodyDirectiveConflict",
  secretVariables: "import.warnings.secretVariables",
  externalRef: "import.warnings.externalRef",
  missingServer: "import.warnings.missingServer",
  securityPlaceholder: "import.warnings.securityPlaceholder",
  deprecatedOperation: "import.warnings.deprecatedOperation",
  pathParameter: "import.warnings.pathParameter",
  headerDropped: "import.warnings.headerDropped",
  headerSanitized: "import.warnings.headerSanitized",
  emptyUrl: "import.warnings.emptyUrl",
  unsupportedMedia: "import.warnings.unsupportedMedia",
  parameterStyle: "import.warnings.parameterStyle",
} as const satisfies Record<ImportWarningCode, string>;

export const ERROR_KEYS = {
  emptyInput: "import.errors.emptyInput",
  invalidJson: "import.errors.invalidJson",
  invalidYaml: "import.errors.invalidYaml",
  unrecognizedFormat: "import.errors.unrecognizedFormat",
  apifoxNative: "import.errors.apifoxNative",
  sourceMismatch: "import.errors.sourceMismatch",
  noRequests: "import.errors.noRequests",
  curlParseFailed: "import.errors.curlParseFailed",
  curlRuntimeMissing: "import.errors.curlRuntimeMissing",
  invalidDocument: "import.errors.invalidDocument",
} as const satisfies Record<ImportErrorCode, string>;
