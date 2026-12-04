// Vite workaround documented by monaco-yaml: importing the worker entry
// through a local shim keeps its `node_modules` dependencies deduped.
import "monaco-yaml/yaml.worker.js";