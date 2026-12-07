// IDEA-compatible XML DOM facade for handler scripts.
//
// Rust parses untrusted XML into a neutral tree (`__httpcParseXML`);
// this file owns the mutable JS tree, parent/sibling pointers, and the
// documented Node/Document/Element surface. HTML parsing is a later
// phase; DOMParser only accepts XML here.

const ELEMENT_NODE = 1;
const TEXT_NODE = 3;
const PROCESSING_INSTRUCTION_NODE = 7;
const COMMENT_NODE = 8;
const DOCUMENT_NODE = 9;

const DOCUMENT_POSITION_DISCONNECTED = 1;
const DOCUMENT_POSITION_PRECEDING = 2;
const DOCUMENT_POSITION_FOLLOWING = 4;
const DOCUMENT_POSITION_CONTAINS = 8;
const DOCUMENT_POSITION_CONTAINED_BY = 16;
const DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC = 32;

class NodeList {
  constructor(items) {
    this._items = items;
    for (let i = 0; i < items.length; i += 1) this[i] = items[i];
  }
  get length() { return this._items.length; }
  item(index) { return this._items[index] ?? null; }
  forEach(callback, thisArg) {
    this._items.forEach((item, index) => callback.call(thisArg, item, index, this));
  }
  entries() { return this._items.entries(); }
  keys() { return this._items.keys(); }
  values() { return this._items.values(); }
  [Symbol.iterator]() { return this._items[Symbol.iterator](); }
}

function descendants(node, out = []) {
  for (const child of node._childNodes) {
    out.push(child);
    descendants(child, out);
  }
  return out;
}

/** HTML attribute names are ASCII case-insensitive; XML names are not. */
function attributeKey(node, name) {
  const text = String(name);
  return node.ownerDocument && node.ownerDocument.__mode === "html"
    ? text.toLowerCase()
    : text;
}

/** HTML tag-name queries are case-insensitive; XML queries are exact. */
function matchesTag(node, wanted) {
  if (node.nodeType !== ELEMENT_NODE) return false;
  const target = String(wanted);
  if (target === "*") return true;
  return node.ownerDocument && node.ownerDocument.__mode === "html"
    ? node.tagName.toLowerCase() === target.toLowerCase()
    : node.tagName === target;
}

function detach(child) {
  if (!child.parentNode) return;
  const siblings = child.parentNode._childNodes;
  const index = siblings.indexOf(child);
  if (index >= 0) siblings.splice(index, 1);
  child.parentNode = null;
}

function documentOrder(node) {
  const root = node.getRootNode();
  return descendants(root).indexOf(node);
}

class Node {
  constructor(ownerDocument) {
    this.ownerDocument = ownerDocument;
    this.parentNode = null;
    this._childNodes = [];
  }
  get childNodes() { return new NodeList([...this._childNodes]); }
  get firstChild() { return this._childNodes[0] ?? null; }
  get lastChild() { return this._childNodes[this._childNodes.length - 1] ?? null; }
  get nextSibling() {
    if (!this.parentNode) return null;
    const siblings = this.parentNode._childNodes;
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  get previousSibling() {
    if (!this.parentNode) return null;
    const siblings = this.parentNode._childNodes;
    const index = siblings.indexOf(this);
    return index > 0 ? siblings[index - 1] : null;
  }
  get parentElement() {
    return this.parentNode && this.parentNode.nodeType === ELEMENT_NODE ? this.parentNode : null;
  }
  get nodeValue() { return null; }
  set nodeValue(_value) {}
  get textContent() { return this._childNodes.map((child) => child.textContent).join(""); }
  set textContent(value) {
    for (const child of this._childNodes) child.parentNode = null;
    this._childNodes = [];
    const text = value === null || value === undefined ? "" : String(value);
    if (text !== "") this.appendChild(this.ownerDocument.createTextNode(text));
  }
  appendChild(child) {
    if (!child || typeof child.nodeType !== "number") throw new Error("appendChild: not a node");
    detach(child);
    child.parentNode = this;
    this._childNodes.push(child);
    return child;
  }
  insertBefore(child, reference) {
    if (!child || typeof child.nodeType !== "number") throw new Error("insertBefore: not a node");
    if (reference === null || reference === undefined) return this.appendChild(child);
    const index = this._childNodes.indexOf(reference);
    if (index < 0) throw new Error("insertBefore: reference is not a child");
    detach(child);
    child.parentNode = this;
    this._childNodes.splice(index, 0, child);
    return child;
  }
  removeChild(child) {
    const index = this._childNodes.indexOf(child);
    if (index < 0) throw new Error("removeChild: not a child");
    this._childNodes.splice(index, 1);
    child.parentNode = null;
    return child;
  }
  replaceChild(newChild, oldChild) {
    const index = this._childNodes.indexOf(oldChild);
    if (index < 0) throw new Error("replaceChild: old child not found");
    detach(newChild);
    newChild.parentNode = this;
    this._childNodes[index] = newChild;
    oldChild.parentNode = null;
    return oldChild;
  }
  hasChildNodes() { return this._childNodes.length > 0; }
  contains(other) {
    for (let node = other; node; node = node.parentNode) {
      if (node === this) return true;
    }
    return false;
  }
  getRootNode() {
    let node = this;
    while (node.parentNode) node = node.parentNode;
    return node;
  }
  isConnected() { return this.getRootNode().nodeType === DOCUMENT_NODE; }
  isSameNode(other) { return this === other; }
  isEqualNode(other) {
    if (!other || this.nodeType !== other.nodeType || this.nodeName !== other.nodeName) return false;
    if (this.nodeValue !== other.nodeValue) return false;
    const left = this._attributes;
    const right = other._attributes;
    if (left && right) {
      if (left.size !== right.size) return false;
      for (const [name, value] of left) if (right.get(name) !== value) return false;
    } else if (left || right) {
      return false;
    }
    if (this._childNodes.length !== other._childNodes.length) return false;
    return this._childNodes.every((child, index) => child.isEqualNode(other._childNodes[index]));
  }
  compareDocumentPosition(other) {
    if (this === other) return 0;
    if (this.getRootNode() !== other.getRootNode()) {
      return DOCUMENT_POSITION_DISCONNECTED | DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC;
    }
    if (this.contains(other)) {
      return DOCUMENT_POSITION_CONTAINED_BY | DOCUMENT_POSITION_FOLLOWING;
    }
    if (other.contains(this)) {
      return DOCUMENT_POSITION_CONTAINS | DOCUMENT_POSITION_PRECEDING;
    }
    return documentOrder(this) < documentOrder(other)
      ? DOCUMENT_POSITION_FOLLOWING
      : DOCUMENT_POSITION_PRECEDING;
  }
  normalize() {
    for (const child of [...this._childNodes]) child.normalize();
    for (let i = this._childNodes.length - 1; i > 0; i -= 1) {
      const current = this._childNodes[i];
      const previous = this._childNodes[i - 1];
      if (current.nodeType === TEXT_NODE && previous.nodeType === TEXT_NODE) {
        previous._value += current._value;
        this.removeChild(current);
      }
    }
    for (const child of [...this._childNodes]) {
      if (child.nodeType === TEXT_NODE && child._value === "") this.removeChild(child);
    }
  }
  cloneNode(_deep = false) { throw new Error("cloneNode: not implemented for this node type"); }
  lookupNamespaceURI(prefix) {
    if (prefix === "xml") return "http://www.w3.org/XML/1998/namespace";
    for (let node = this; node; node = node.parentNode) {
      if (!node._attributes) continue;
      for (const [name, value] of node._attributes) {
        if ((prefix === null || prefix === undefined) && name === "xmlns") return value;
        if (name === `xmlns:${prefix}`) return value;
      }
    }
    return null;
  }
  lookupPrefix(namespaceURI) {
    if (namespaceURI === "http://www.w3.org/XML/1998/namespace") return "xml";
    for (let node = this; node; node = node.parentNode) {
      if (!node._attributes) continue;
      for (const [name, value] of node._attributes) {
        if (value !== namespaceURI) continue;
        if (name === "xmlns") return null;
        if (name.startsWith("xmlns:")) return name.slice(6);
      }
    }
    return null;
  }
  isDefaultNamespace(namespaceURI) {
    const actual = this.lookupNamespaceURI(null);
    return (actual ?? null) === (namespaceURI ?? null);
  }
}

class Element extends Node {
  constructor(ownerDocument, name, attributes = []) {
    super(ownerDocument);
    // Browser DOM upper-cases HTML element names; XML keeps the parsed
    // spelling. Queries lower-case both sides for HTML documents.
    this.tagName = ownerDocument && ownerDocument.__mode === "html"
      ? String(name).toUpperCase()
      : String(name);
    this._attributes = new Map(attributes.map(([key, value]) => [String(key), String(value)]));
  }
  get nodeType() { return ELEMENT_NODE; }
  get nodeName() { return this.tagName; }
  get id() { return this.getAttribute("id") ?? ""; }
  set id(value) { this.setAttribute("id", value); }
  get className() { return this.getAttribute("class") ?? ""; }
  set className(value) { this.setAttribute("class", value); }
  getAttribute(name) {
    const key = attributeKey(this, name);
    return this._attributes.has(key) ? this._attributes.get(key) : null;
  }
  setAttribute(name, value) { this._attributes.set(attributeKey(this, name), String(value)); }
  removeAttribute(name) { this._attributes.delete(attributeKey(this, name)); }
  hasAttribute(name) { return this._attributes.has(attributeKey(this, name)); }
  getAttributeNames() { return [...this._attributes.keys()]; }
  get children() {
    return new NodeList(this._childNodes.filter((child) => child.nodeType === ELEMENT_NODE));
  }
  get childElementCount() { return this.children.length; }
  get firstElementChild() { return this._childNodes.find((child) => child.nodeType === ELEMENT_NODE) ?? null; }
  get lastElementChild() {
    for (let i = this._childNodes.length - 1; i >= 0; i -= 1) {
      if (this._childNodes[i].nodeType === ELEMENT_NODE) return this._childNodes[i];
    }
    return null;
  }
  getElementsByTagName(name) {
    return new NodeList(descendants(this).filter((node) => matchesTag(node, name)));
  }
  getElementsByClassName(name) {
    const wanted = String(name).split(/\s+/).filter(Boolean);
    return new NodeList(
      descendants(this).filter((node) => {
        if (node.nodeType !== ELEMENT_NODE) return false;
        const classes = node.className.split(/\s+/).filter(Boolean);
        return wanted.every((token) => classes.includes(token));
      }),
    );
  }
  getElementsByName(name) {
    const wanted = String(name);
    return new NodeList(
      descendants(this).filter(
        (node) => node.nodeType === ELEMENT_NODE && node.getAttribute("name") === wanted,
      ),
    );
  }
  getElementById(id) {
    const wanted = String(id);
    return (
      descendants(this).find(
        (node) => node.nodeType === ELEMENT_NODE && node.getAttribute("id") === wanted,
      ) ?? null
    );
  }
  cloneNode(deep = false) {
    const clone = new Element(this.ownerDocument, this.tagName, [...this._attributes]);
    if (deep) {
      for (const child of this._childNodes) {
        const copied = child.cloneNode(true);
        copied.parentNode = clone;
        clone._childNodes.push(copied);
      }
    }
    return clone;
  }
}

class Text extends Node {
  constructor(ownerDocument, value) {
    super(ownerDocument);
    this._value = String(value);
  }
  get nodeType() { return TEXT_NODE; }
  get nodeName() { return "#text"; }
  get nodeValue() { return this._value; }
  set nodeValue(value) { this._value = String(value); }
  get textContent() { return this._value; }
  set textContent(value) { this._value = String(value); }
  cloneNode(_deep = false) { return new Text(this.ownerDocument, this._value); }
}

class Comment extends Node {
  constructor(ownerDocument, value) {
    super(ownerDocument);
    this._value = String(value);
  }
  get nodeType() { return COMMENT_NODE; }
  get nodeName() { return "#comment"; }
  get nodeValue() { return this._value; }
  set nodeValue(value) { this._value = String(value); }
  get textContent() { return this._value; }
  set textContent(value) { this._value = String(value); }
  cloneNode(_deep = false) { return new Comment(this.ownerDocument, this._value); }
}

class ProcessingInstruction extends Node {
  constructor(ownerDocument, target, value) {
    super(ownerDocument);
    this.target = String(target);
    this._value = String(value ?? "");
  }
  get nodeType() { return PROCESSING_INSTRUCTION_NODE; }
  get nodeName() { return this.target; }
  get nodeValue() { return this._value; }
  set nodeValue(value) { this._value = String(value); }
  get textContent() { return this._value; }
  set textContent(value) { this._value = String(value); }
  cloneNode(_deep = false) {
    return new ProcessingInstruction(this.ownerDocument, this.target, this._value);
  }
}

class Document extends Node {
  constructor(mode = "xml") {
    super(null);
    this.ownerDocument = this;
    this.__mode = mode;
    this.__xml = null;
  }
  get nodeType() { return DOCUMENT_NODE; }
  get nodeName() { return "#document"; }
  get documentElement() {
    return this._childNodes.find((child) => child.nodeType === ELEMENT_NODE) ?? null;
  }
  get head() {
    const html = this.documentElement;
    if (!html) return null;
    return (
      html._childNodes.find(
        (child) => child.nodeType === ELEMENT_NODE && child.tagName.toLowerCase() === "head",
      ) ?? null
    );
  }
  get body() {
    const html = this.documentElement;
    if (!html) return null;
    return (
      html._childNodes.find(
        (child) => child.nodeType === ELEMENT_NODE && child.tagName.toLowerCase() === "body",
      ) ?? null
    );
  }
  createElement(name) {
    const local = this.__mode === "html" ? String(name).toLowerCase() : String(name);
    return new Element(this, local);
  }
  createTextNode(value) { return new Text(this, value); }
  createComment(value) { return new Comment(this, value); }
  getElementsByTagName(name) {
    return new NodeList(descendants(this).filter((node) => matchesTag(node, name)));
  }
  getElementsByClassName(name) {
    const wanted = String(name).split(/\s+/).filter(Boolean);
    return new NodeList(
      descendants(this).filter((node) => {
        if (node.nodeType !== ELEMENT_NODE) return false;
        const classes = node.className.split(/\s+/).filter(Boolean);
        return wanted.every((token) => classes.includes(token));
      }),
    );
  }
  getElementsByName(name) {
    const wanted = String(name);
    return new NodeList(
      descendants(this).filter(
        (node) => node.nodeType === ELEMENT_NODE && node.getAttribute("name") === wanted,
      ),
    );
  }
  getElementById(id) {
    const wanted = String(id);
    return (
      descendants(this).find(
        (node) => node.nodeType === ELEMENT_NODE && node.getAttribute("id") === wanted,
      ) ?? null
    );
  }
  cloneNode(deep = false) {
    const clone = new Document(this.__mode);
    clone.__xml = this.__xml;
    if (deep) {
      for (const child of this._childNodes) {
        const copied = child.cloneNode(true);
        copied.parentNode = clone;
        clone._childNodes.push(copied);
      }
    }
    return clone;
  }
}

Node.ELEMENT_NODE = ELEMENT_NODE;
Node.TEXT_NODE = TEXT_NODE;
Node.PROCESSING_INSTRUCTION_NODE = PROCESSING_INSTRUCTION_NODE;
Node.COMMENT_NODE = COMMENT_NODE;
Node.DOCUMENT_NODE = DOCUMENT_NODE;
Node.DOCUMENT_POSITION_DISCONNECTED = DOCUMENT_POSITION_DISCONNECTED;
Node.DOCUMENT_POSITION_PRECEDING = DOCUMENT_POSITION_PRECEDING;
Node.DOCUMENT_POSITION_FOLLOWING = DOCUMENT_POSITION_FOLLOWING;
Node.DOCUMENT_POSITION_CONTAINS = DOCUMENT_POSITION_CONTAINS;
Node.DOCUMENT_POSITION_CONTAINED_BY = DOCUMENT_POSITION_CONTAINED_BY;
Node.DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC = DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC;

function buildDomNode(document, source) {
  switch (source.type) {
    case "element": {
      const element = new Element(document, source.name, source.attributes || []);
      for (const child of source.children || []) {
        const node = buildDomNode(document, child);
        node.parentNode = element;
        element._childNodes.push(node);
      }
      return element;
    }
    case "text":
      return new Text(document, source.value);
    case "comment":
      return new Comment(document, source.value);
    case "processinginstruction":
      return new ProcessingInstruction(document, source.target, source.value);
    default:
      throw new Error(`unknown DOM node type: ${source.type}`);
  }
}

function parseXmlDocument(text) {
  const envelope = JSON.parse(__httpcParseXML(String(text)));
  if (envelope.error) throw new Error(envelope.error);
  const document = new Document();
  document.__xml = String(text);
  for (const child of envelope.document.children || []) {
    const node = buildDomNode(document, child);
    node.parentNode = document;
    document._childNodes.push(node);
  }
  return document;
}

function parseHtmlDocument(text) {
  const envelope = JSON.parse(__httpcParseHTML(String(text)));
  if (envelope.error) throw new Error(envelope.error);
  const document = new Document("html");
  for (const child of envelope.document.children || []) {
    const node = buildDomNode(document, child);
    node.parentNode = document;
    document._childNodes.push(node);
  }
  return document;
}

class DOMParser {
  parseFromString(text, type) {
    const mime = String(type || "").toLowerCase();
    if (mime === "text/html") return parseHtmlDocument(text);
    if (mime === "application/xml" || mime === "text/xml" || mime.endsWith("+xml")) {
      return parseXmlDocument(text);
    }
    throw new Error(`DOMParser: unsupported type ${type} (use application/xml or text/html)`);
  }
}

globalThis.Node = Node;
globalThis.NodeList = NodeList;
globalThis.Element = Element;
globalThis.Text = Text;
globalThis.Comment = Comment;
globalThis.ProcessingInstruction = ProcessingInstruction;
globalThis.Document = Document;
globalThis.DOMParser = DOMParser;
