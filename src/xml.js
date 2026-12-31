// XPath for scripts: `document.evaluate` and its results. The expressions are read and worked out in xpath.rs.
(function (g) {
  const { N, ID, def, wrap, isNode, attrNode, mixin, Attr, Document, version, fail, expose } = g.__inner;
  const TYPES = { ANY_TYPE: 0, NUMBER_TYPE: 1, STRING_TYPE: 2, BOOLEAN_TYPE: 3, UNORDERED_NODE_ITERATOR_TYPE: 4, ORDERED_NODE_ITERATOR_TYPE: 5,
    UNORDERED_NODE_SNAPSHOT_TYPE: 6, ORDERED_NODE_SNAPSHOT_TYPE: 7, ANY_UNORDERED_NODE_TYPE: 8, FIRST_ORDERED_NODE_TYPE: 9 };
  const hidden = Symbol('made here');
  class XPathResult {
    constructor(key, type, value) {
      if (key !== hidden) throw new TypeError('Illegal constructor');
      def(this, '_type', type); def(this, '_value', value); def(this, '_at', 0); def(this, '_ver', version());
    }
    _need(...types) { if (!types.includes(this._type)) throw new TypeError('The result is not of a type that has this'); return this._value; }
    get resultType() { return this._type; }
    get numberValue() { return this._need(1); }
    get stringValue() { return this._need(2); }
    get booleanValue() { return this._need(3); }
    get singleNodeValue() { return this._need(8, 9)[0] || null; }
    get snapshotLength() { return this._need(6, 7).length; }
    get invalidIteratorState() { return (this._type === 4 || this._type === 5) && this._ver !== version(); }
    iterateNext() {
      const list = this._need(4, 5);
      if (this.invalidIteratorState) fail('InvalidStateError', 'the document has changed since the expression was worked out');
      return list[this._at++] || null;
    }
    snapshotItem(i) { return this._need(6, 7)[i >>> 0] || null; }
  }
  for (const k in TYPES) for (const o of [XPathResult, XPathResult.prototype]) Object.defineProperty(o, k, { value: TYPES[k], enumerable: true });
  class XPathExpression {
    constructor(key, text, spaces) {
      if (key !== hidden) throw new TypeError('Illegal constructor');
      def(this, '_text', text); def(this, '_spaces', spaces);
    }
    evaluate(node, type, result) {
      if (!isNode(node) && !(node instanceof Attr)) throw new TypeError('The context is not a Node');
      type = type === undefined ? 0 : type & 0xFFFF;
      const kind = node.nodeType;
      if (kind === 10 || kind === 11 || type > 9) fail('NotSupportedError');
      // An attribute that is on no element has nothing around it, and is not looked into.
      if (kind === 2 && !node.ownerElement) fail('NotSupportedError');
      const ask = (text) => {
        const v = N.xpath(text, (kind === 2 ? node.ownerElement : node)[ID], kind === 2 ? node.name : null, ...this._spaces);
        return v === null ? fail('SyntaxError', 'The expression cannot be worked out: ' + text) : v;
      };
      const call = type === 1 ? 'number' : type === 2 ? 'string' : type === 3 ? 'boolean' : null;
      let value = ask(call ? call + '(' + this._text + ')' : this._text);
      if (Array.isArray(value)) {
        value = value.map((v) => (v.length > 1 ? attrNode(wrap(v[0]), v[1]) : wrap(v[0])));
        if (type === 0) type = 4;
      } else if (type === 0) type = typeof value === 'number' ? 1 : typeof value === 'string' ? 2 : 3;
      else if (!call) throw new TypeError('The result is not a set of nodes');
      return new XPathResult(hidden, type, value);
    }
  }
  const Evaluating = {
    createExpression(text, resolver) {
      text = String(text);
      const names = N.xpathNames(text);
      if (names === null) fail('SyntaxError', 'not an XPath expression: ' + text);
      const spaces = [];
      for (const p of names) {
        let ns = null;
        if (resolver !== null && resolver !== undefined) {
          if (typeof resolver === 'function') ns = resolver(p);
          else if (typeof resolver.lookupNamespaceURI === 'function') ns = resolver.lookupNamespaceURI(p);
          else throw new TypeError('The resolver has no lookupNamespaceURI');
        } else if (p === 'xml') ns = 'http://www.w3.org/XML/1998/namespace';
        if (ns === null || ns === undefined) fail('NamespaceError', 'unknown prefix: ' + p);
        spaces.push(p, String(ns));
      }
      return new XPathExpression(hidden, text, spaces);
    },
    createNSResolver(node) { if (!isNode(node) && !(node instanceof Attr)) throw new TypeError('not a Node'); return node; },
    evaluate(text, node, resolver, type, result) {
      if (arguments.length < 2) throw new TypeError('2 arguments required');
      if (!isNode(node)) throw new TypeError('The context is not a Node');
      return Evaluating.createExpression(text, resolver).evaluate(node, type, result);
    },
  };
  mixin(Document, null, Evaluating);
  class XPathEvaluator {}
  mixin(XPathEvaluator, null, Evaluating);
  expose('XPathResult', XPathResult); expose('XPathExpression', XPathExpression); expose('XPathEvaluator', XPathEvaluator);
})(globalThis);
