// node_modules/.deno/@lit+reactive-element@2.1.2/node_modules/@lit/reactive-element/css-tag.js
/**
* @license
* Copyright 2019 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/
var t$3 = globalThis;
var e$2 = t$3.ShadowRoot && (void 0 === t$3.ShadyCSS || t$3.ShadyCSS.nativeShadow) && "adoptedStyleSheets" in Document.prototype && "replace" in CSSStyleSheet.prototype;
var s$2 = Symbol();
var o$4 = /* @__PURE__ */ new WeakMap();
var n$3 = class {
	constructor(t, e, o) {
		if (this._$cssResult$ = !0, o !== s$2) throw Error("CSSResult is not constructable. Use `unsafeCSS` or `css` instead.");
		this.cssText = t, this.t = e;
	}
	get styleSheet() {
		let t = this.o;
		const s = this.t;
		if (e$2 && void 0 === t) {
			const e = void 0 !== s && 1 === s.length;
			e && (t = o$4.get(s)), void 0 === t && ((this.o = t = new CSSStyleSheet()).replaceSync(this.cssText), e && o$4.set(s, t));
		}
		return t;
	}
	toString() {
		return this.cssText;
	}
};
var r$4 = (t) => new n$3("string" == typeof t ? t : t + "", void 0, s$2);
var S$1 = (s, o) => {
	if (e$2) s.adoptedStyleSheets = o.map((t) => t instanceof CSSStyleSheet ? t : t.styleSheet);
	else for (const e of o) {
		const o = document.createElement("style"), n = t$3.litNonce;
		void 0 !== n && o.setAttribute("nonce", n), o.textContent = e.cssText, s.appendChild(o);
	}
};
var c$2 = e$2 ? (t) => t : (t) => t instanceof CSSStyleSheet ? ((t) => {
	let e = "";
	for (const s of t.cssRules) e += s.cssText;
	return r$4(e);
})(t) : t;
// node_modules/.deno/@lit+reactive-element@2.1.2/node_modules/@lit/reactive-element/reactive-element.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/ var { is: i$2, defineProperty: e$1, getOwnPropertyDescriptor: h$1, getOwnPropertyNames: r$3, getOwnPropertySymbols: o$3, getPrototypeOf: n$2 } = Object, a$1 = globalThis, c$1 = a$1.trustedTypes, l$1 = c$1 ? c$1.emptyScript : "", p$1 = a$1.reactiveElementPolyfillSupport, d$1 = (t, s) => t, u$1 = {
	toAttribute(t, s) {
		switch (s) {
			case Boolean:
				t = t ? l$1 : null;
				break;
			case Object:
			case Array: t = null == t ? t : JSON.stringify(t);
		}
		return t;
	},
	fromAttribute(t, s) {
		let i = t;
		switch (s) {
			case Boolean:
				i = null !== t;
				break;
			case Number:
				i = null === t ? null : Number(t);
				break;
			case Object:
			case Array: try {
				i = JSON.parse(t);
			} catch (t) {
				i = null;
			}
		}
		return i;
	}
}, f$1 = (t, s) => !i$2(t, s), b$1 = {
	attribute: !0,
	type: String,
	converter: u$1,
	reflect: !1,
	useDefault: !1,
	hasChanged: f$1
};
Symbol.metadata ??= Symbol("metadata"), a$1.litPropertyMetadata ??= /* @__PURE__ */ new WeakMap();
var y$1 = class extends HTMLElement {
	static addInitializer(t) {
		this._$Ei(), (this.l ??= []).push(t);
	}
	static get observedAttributes() {
		return this.finalize(), this._$Eh && [...this._$Eh.keys()];
	}
	static createProperty(t, s = b$1) {
		if (s.state && (s.attribute = !1), this._$Ei(), this.prototype.hasOwnProperty(t) && ((s = Object.create(s)).wrapped = !0), this.elementProperties.set(t, s), !s.noAccessor) {
			const i = Symbol(), h = this.getPropertyDescriptor(t, i, s);
			void 0 !== h && e$1(this.prototype, t, h);
		}
	}
	static getPropertyDescriptor(t, s, i) {
		const { get: e, set: r } = h$1(this.prototype, t) ?? {
			get() {
				return this[s];
			},
			set(t) {
				this[s] = t;
			}
		};
		return {
			get: e,
			set(s) {
				const h = e?.call(this);
				r?.call(this, s), this.requestUpdate(t, h, i);
			},
			configurable: !0,
			enumerable: !0
		};
	}
	static getPropertyOptions(t) {
		return this.elementProperties.get(t) ?? b$1;
	}
	static _$Ei() {
		if (this.hasOwnProperty(d$1("elementProperties"))) return;
		const t = n$2(this);
		t.finalize(), void 0 !== t.l && (this.l = [...t.l]), this.elementProperties = new Map(t.elementProperties);
	}
	static finalize() {
		if (this.hasOwnProperty(d$1("finalized"))) return;
		if (this.finalized = !0, this._$Ei(), this.hasOwnProperty(d$1("properties"))) {
			const t = this.properties, s = [...r$3(t), ...o$3(t)];
			for (const i of s) this.createProperty(i, t[i]);
		}
		const t = this[Symbol.metadata];
		if (null !== t) {
			const s = litPropertyMetadata.get(t);
			if (void 0 !== s) for (const [t, i] of s) this.elementProperties.set(t, i);
		}
		this._$Eh = /* @__PURE__ */ new Map();
		for (const [t, s] of this.elementProperties) {
			const i = this._$Eu(t, s);
			void 0 !== i && this._$Eh.set(i, t);
		}
		this.elementStyles = this.finalizeStyles(this.styles);
	}
	static finalizeStyles(s) {
		const i = [];
		if (Array.isArray(s)) {
			const e = new Set(s.flat(1 / 0).reverse());
			for (const s of e) i.unshift(c$2(s));
		} else void 0 !== s && i.push(c$2(s));
		return i;
	}
	static _$Eu(t, s) {
		const i = s.attribute;
		return !1 === i ? void 0 : "string" == typeof i ? i : "string" == typeof t ? t.toLowerCase() : void 0;
	}
	constructor() {
		super(), this._$Ep = void 0, this.isUpdatePending = !1, this.hasUpdated = !1, this._$Em = null, this._$Ev();
	}
	_$Ev() {
		this._$ES = new Promise((t) => this.enableUpdating = t), this._$AL = /* @__PURE__ */ new Map(), this._$E_(), this.requestUpdate(), this.constructor.l?.forEach((t) => t(this));
	}
	addController(t) {
		(this._$EO ??= /* @__PURE__ */ new Set()).add(t), void 0 !== this.renderRoot && this.isConnected && t.hostConnected?.();
	}
	removeController(t) {
		this._$EO?.delete(t);
	}
	_$E_() {
		const t = /* @__PURE__ */ new Map(), s = this.constructor.elementProperties;
		for (const i of s.keys()) this.hasOwnProperty(i) && (t.set(i, this[i]), delete this[i]);
		t.size > 0 && (this._$Ep = t);
	}
	createRenderRoot() {
		const t = this.shadowRoot ?? this.attachShadow(this.constructor.shadowRootOptions);
		return S$1(t, this.constructor.elementStyles), t;
	}
	connectedCallback() {
		this.renderRoot ??= this.createRenderRoot(), this.enableUpdating(!0), this._$EO?.forEach((t) => t.hostConnected?.());
	}
	enableUpdating(t) {}
	disconnectedCallback() {
		this._$EO?.forEach((t) => t.hostDisconnected?.());
	}
	attributeChangedCallback(t, s, i) {
		this._$AK(t, i);
	}
	_$ET(t, s) {
		const i = this.constructor.elementProperties.get(t), e = this.constructor._$Eu(t, i);
		if (void 0 !== e && !0 === i.reflect) {
			const h = (void 0 !== i.converter?.toAttribute ? i.converter : u$1).toAttribute(s, i.type);
			this._$Em = t, null == h ? this.removeAttribute(e) : this.setAttribute(e, h), this._$Em = null;
		}
	}
	_$AK(t, s) {
		const i = this.constructor, e = i._$Eh.get(t);
		if (void 0 !== e && this._$Em !== e) {
			const t = i.getPropertyOptions(e), h = "function" == typeof t.converter ? { fromAttribute: t.converter } : void 0 !== t.converter?.fromAttribute ? t.converter : u$1;
			this._$Em = e;
			const r = h.fromAttribute(s, t.type);
			this[e] = r ?? this._$Ej?.get(e) ?? r, this._$Em = null;
		}
	}
	requestUpdate(t, s, i, e = !1, h) {
		if (void 0 !== t) {
			const r = this.constructor;
			if (!1 === e && (h = this[t]), i ??= r.getPropertyOptions(t), !((i.hasChanged ?? f$1)(h, s) || i.useDefault && i.reflect && h === this._$Ej?.get(t) && !this.hasAttribute(r._$Eu(t, i)))) return;
			this.C(t, s, i);
		}
		!1 === this.isUpdatePending && (this._$ES = this._$EP());
	}
	C(t, s, { useDefault: i, reflect: e, wrapped: h }, r) {
		i && !(this._$Ej ??= /* @__PURE__ */ new Map()).has(t) && (this._$Ej.set(t, r ?? s ?? this[t]), !0 !== h || void 0 !== r) || (this._$AL.has(t) || (this.hasUpdated || i || (s = void 0), this._$AL.set(t, s)), !0 === e && this._$Em !== t && (this._$Eq ??= /* @__PURE__ */ new Set()).add(t));
	}
	async _$EP() {
		this.isUpdatePending = !0;
		try {
			await this._$ES;
		} catch (t) {
			Promise.reject(t);
		}
		const t = this.scheduleUpdate();
		return null != t && await t, !this.isUpdatePending;
	}
	scheduleUpdate() {
		return this.performUpdate();
	}
	performUpdate() {
		if (!this.isUpdatePending) return;
		if (!this.hasUpdated) {
			if (this.renderRoot ??= this.createRenderRoot(), this._$Ep) {
				for (const [t, s] of this._$Ep) this[t] = s;
				this._$Ep = void 0;
			}
			const t = this.constructor.elementProperties;
			if (t.size > 0) for (const [s, i] of t) {
				const { wrapped: t } = i, e = this[s];
				!0 !== t || this._$AL.has(s) || void 0 === e || this.C(s, void 0, i, e);
			}
		}
		let t = !1;
		const s = this._$AL;
		try {
			t = this.shouldUpdate(s), t ? (this.willUpdate(s), this._$EO?.forEach((t) => t.hostUpdate?.()), this.update(s)) : this._$EM();
		} catch (s) {
			throw t = !1, this._$EM(), s;
		}
		t && this._$AE(s);
	}
	willUpdate(t) {}
	_$AE(t) {
		this._$EO?.forEach((t) => t.hostUpdated?.()), this.hasUpdated || (this.hasUpdated = !0, this.firstUpdated(t)), this.updated(t);
	}
	_$EM() {
		this._$AL = /* @__PURE__ */ new Map(), this.isUpdatePending = !1;
	}
	get updateComplete() {
		return this.getUpdateComplete();
	}
	getUpdateComplete() {
		return this._$ES;
	}
	shouldUpdate(t) {
		return !0;
	}
	update(t) {
		this._$Eq &&= this._$Eq.forEach((t) => this._$ET(t, this[t])), this._$EM();
	}
	updated(t) {}
	firstUpdated(t) {}
};
y$1.elementStyles = [], y$1.shadowRootOptions = { mode: "open" }, y$1[d$1("elementProperties")] = /* @__PURE__ */ new Map(), y$1[d$1("finalized")] = /* @__PURE__ */ new Map(), p$1?.({ ReactiveElement: y$1 }), (a$1.reactiveElementVersions ??= []).push("2.1.2");
// node_modules/.deno/lit-html@3.3.3/node_modules/lit-html/lit-html.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/
var t$2 = globalThis;
var i$1 = (t) => t;
var s$1 = t$2.trustedTypes;
var e = s$1 ? s$1.createPolicy("lit-html", { createHTML: (t) => t }) : void 0;
var h = "$lit$";
var o$2 = `lit$${Math.random().toFixed(9).slice(2)}$`;
var n$1 = "?" + o$2;
var r$2 = `<${n$1}>`;
var l = document;
var c = () => l.createComment("");
var a = (t) => null === t || "object" != typeof t && "function" != typeof t;
var u = Array.isArray;
var d = (t) => u(t) || "function" == typeof t?.[Symbol.iterator];
var f = "[ 	\n\f\r]";
var v = /<(?:(!--|\/[^a-zA-Z])|(\/?[a-zA-Z][^>\s]*)|(\/?$))/g;
var _ = /-->/g;
var m = />/g;
var p = RegExp(`>|${f}(?:([^\\s"'>=/]+)(${f}*=${f}*(?:[^ \t\n\f\r"'\`<>=]|("|')|))|$)`, "g");
var g = /'/g;
var $ = /"/g;
var y = /^(?:script|style|textarea|title)$/i;
var x = (t) => (i, ...s) => ({
	_$litType$: t,
	strings: i,
	values: s
});
var b = x(1);
var w = x(2);
var E = Symbol.for("lit-noChange");
var A = Symbol.for("lit-nothing");
var C = /* @__PURE__ */ new WeakMap();
var P = l.createTreeWalker(l, 129);
function V(t, i) {
	if (!u(t) || !t.hasOwnProperty("raw")) throw Error("invalid template strings array");
	return void 0 !== e ? e.createHTML(i) : i;
}
var N = (t, i) => {
	const s = t.length - 1, e = [];
	let n, l = 2 === i ? "<svg>" : 3 === i ? "<math>" : "", c = v;
	for (let i = 0; i < s; i++) {
		const s = t[i];
		let a, u, d = -1, f = 0;
		for (; f < s.length && (c.lastIndex = f, u = c.exec(s), null !== u);) f = c.lastIndex, c === v ? "!--" === u[1] ? c = _ : void 0 !== u[1] ? c = m : void 0 !== u[2] ? (y.test(u[2]) && (n = RegExp("</" + u[2], "g")), c = p) : void 0 !== u[3] && (c = p) : c === p ? ">" === u[0] ? (c = n ?? v, d = -1) : void 0 === u[1] ? d = -2 : (d = c.lastIndex - u[2].length, a = u[1], c = void 0 === u[3] ? p : "\"" === u[3] ? $ : g) : c === $ || c === g ? c = p : c === _ || c === m ? c = v : (c = p, n = void 0);
		const x = c === p && t[i + 1].startsWith("/>") ? " " : "";
		l += c === v ? s + r$2 : d >= 0 ? (e.push(a), s.slice(0, d) + h + s.slice(d) + o$2 + x) : s + o$2 + (-2 === d ? i : x);
	}
	return [V(t, l + (t[s] || "<?>") + (2 === i ? "</svg>" : 3 === i ? "</math>" : "")), e];
};
var S = class S {
	constructor({ strings: t, _$litType$: i }, e) {
		let r;
		this.parts = [];
		let l = 0, a = 0;
		const u = t.length - 1, d = this.parts, [f, v] = N(t, i);
		if (this.el = S.createElement(f, e), P.currentNode = this.el.content, 2 === i || 3 === i) {
			const t = this.el.content.firstChild;
			t.replaceWith(...t.childNodes);
		}
		for (; null !== (r = P.nextNode()) && d.length < u;) {
			if (1 === r.nodeType) {
				if (r.hasAttributes()) for (const t of r.getAttributeNames()) if (t.endsWith(h)) {
					const i = v[a++], s = r.getAttribute(t).split(o$2), e = /([.?@])?(.*)/.exec(i);
					d.push({
						type: 1,
						index: l,
						name: e[2],
						strings: s,
						ctor: "." === e[1] ? I : "?" === e[1] ? L : "@" === e[1] ? z : H
					}), r.removeAttribute(t);
				} else t.startsWith(o$2) && (d.push({
					type: 6,
					index: l
				}), r.removeAttribute(t));
				if (y.test(r.tagName)) {
					const t = r.textContent.split(o$2), i = t.length - 1;
					if (i > 0) {
						r.textContent = s$1 ? s$1.emptyScript : "";
						for (let s = 0; s < i; s++) r.append(t[s], c()), P.nextNode(), d.push({
							type: 2,
							index: ++l
						});
						r.append(t[i], c());
					}
				}
			} else if (8 === r.nodeType) if (r.data === n$1) d.push({
				type: 2,
				index: l
			});
			else {
				let t = -1;
				for (; -1 !== (t = r.data.indexOf(o$2, t + 1));) d.push({
					type: 7,
					index: l
				}), t += o$2.length - 1;
			}
			l++;
		}
	}
	static createElement(t, i) {
		const s = l.createElement("template");
		return s.innerHTML = t, s;
	}
};
function M(t, i, s = t, e) {
	if (i === E) return i;
	let h = void 0 !== e ? s._$Co?.[e] : s._$Cl;
	const o = a(i) ? void 0 : i._$litDirective$;
	return h?.constructor !== o && (h?._$AO?.(!1), void 0 === o ? h = void 0 : (h = new o(t), h._$AT(t, s, e)), void 0 !== e ? (s._$Co ??= [])[e] = h : s._$Cl = h), void 0 !== h && (i = M(t, h._$AS(t, i.values), h, e)), i;
}
var R = class {
	constructor(t, i) {
		this._$AV = [], this._$AN = void 0, this._$AD = t, this._$AM = i;
	}
	get parentNode() {
		return this._$AM.parentNode;
	}
	get _$AU() {
		return this._$AM._$AU;
	}
	u(t) {
		const { el: { content: i }, parts: s } = this._$AD, e = (t?.creationScope ?? l).importNode(i, !0);
		P.currentNode = e;
		let h = P.nextNode(), o = 0, n = 0, r = s[0];
		for (; void 0 !== r;) {
			if (o === r.index) {
				let i;
				2 === r.type ? i = new k(h, h.nextSibling, this, t) : 1 === r.type ? i = new r.ctor(h, r.name, r.strings, this, t) : 6 === r.type && (i = new Z(h, this, t)), this._$AV.push(i), r = s[++n];
			}
			o !== r?.index && (h = P.nextNode(), o++);
		}
		return P.currentNode = l, e;
	}
	p(t) {
		let i = 0;
		for (const s of this._$AV) void 0 !== s && (void 0 !== s.strings ? (s._$AI(t, s, i), i += s.strings.length - 2) : s._$AI(t[i])), i++;
	}
};
var k = class k {
	get _$AU() {
		return this._$AM?._$AU ?? this._$Cv;
	}
	constructor(t, i, s, e) {
		this.type = 2, this._$AH = A, this._$AN = void 0, this._$AA = t, this._$AB = i, this._$AM = s, this.options = e, this._$Cv = e?.isConnected ?? !0;
	}
	get parentNode() {
		let t = this._$AA.parentNode;
		const i = this._$AM;
		return void 0 !== i && 11 === t?.nodeType && (t = i.parentNode), t;
	}
	get startNode() {
		return this._$AA;
	}
	get endNode() {
		return this._$AB;
	}
	_$AI(t, i = this) {
		t = M(this, t, i), a(t) ? t === A || null == t || "" === t ? (this._$AH !== A && this._$AR(), this._$AH = A) : t !== this._$AH && t !== E && this._(t) : void 0 !== t._$litType$ ? this.$(t) : void 0 !== t.nodeType ? this.T(t) : d(t) ? this.k(t) : this._(t);
	}
	O(t) {
		return this._$AA.parentNode.insertBefore(t, this._$AB);
	}
	T(t) {
		this._$AH !== t && (this._$AR(), this._$AH = this.O(t));
	}
	_(t) {
		this._$AH !== A && a(this._$AH) ? this._$AA.nextSibling.data = t : this.T(l.createTextNode(t)), this._$AH = t;
	}
	$(t) {
		const { values: i, _$litType$: s } = t, e = "number" == typeof s ? this._$AC(t) : (void 0 === s.el && (s.el = S.createElement(V(s.h, s.h[0]), this.options)), s);
		if (this._$AH?._$AD === e) this._$AH.p(i);
		else {
			const t = new R(e, this), s = t.u(this.options);
			t.p(i), this.T(s), this._$AH = t;
		}
	}
	_$AC(t) {
		let i = C.get(t.strings);
		return void 0 === i && C.set(t.strings, i = new S(t)), i;
	}
	k(t) {
		u(this._$AH) || (this._$AH = [], this._$AR());
		const i = this._$AH;
		let s, e = 0;
		for (const h of t) e === i.length ? i.push(s = new k(this.O(c()), this.O(c()), this, this.options)) : s = i[e], s._$AI(h), e++;
		e < i.length && (this._$AR(s && s._$AB.nextSibling, e), i.length = e);
	}
	_$AR(t = this._$AA.nextSibling, s) {
		for (this._$AP?.(!1, !0, s); t !== this._$AB;) {
			const s = i$1(t).nextSibling;
			i$1(t).remove(), t = s;
		}
	}
	setConnected(t) {
		void 0 === this._$AM && (this._$Cv = t, this._$AP?.(t));
	}
};
var H = class {
	get tagName() {
		return this.element.tagName;
	}
	get _$AU() {
		return this._$AM._$AU;
	}
	constructor(t, i, s, e, h) {
		this.type = 1, this._$AH = A, this._$AN = void 0, this.element = t, this.name = i, this._$AM = e, this.options = h, s.length > 2 || "" !== s[0] || "" !== s[1] ? (this._$AH = Array(s.length - 1).fill(/* @__PURE__ */ new String()), this.strings = s) : this._$AH = A;
	}
	_$AI(t, i = this, s, e) {
		const h = this.strings;
		let o = !1;
		if (void 0 === h) t = M(this, t, i, 0), o = !a(t) || t !== this._$AH && t !== E, o && (this._$AH = t);
		else {
			const e = t;
			let n, r;
			for (t = h[0], n = 0; n < h.length - 1; n++) r = M(this, e[s + n], i, n), r === E && (r = this._$AH[n]), o ||= !a(r) || r !== this._$AH[n], r === A ? t = A : t !== A && (t += (r ?? "") + h[n + 1]), this._$AH[n] = r;
		}
		o && !e && this.j(t);
	}
	j(t) {
		t === A ? this.element.removeAttribute(this.name) : this.element.setAttribute(this.name, t ?? "");
	}
};
var I = class extends H {
	constructor() {
		super(...arguments), this.type = 3;
	}
	j(t) {
		this.element[this.name] = t === A ? void 0 : t;
	}
};
var L = class extends H {
	constructor() {
		super(...arguments), this.type = 4;
	}
	j(t) {
		this.element.toggleAttribute(this.name, !!t && t !== A);
	}
};
var z = class extends H {
	constructor(t, i, s, e, h) {
		super(t, i, s, e, h), this.type = 5;
	}
	_$AI(t, i = this) {
		if ((t = M(this, t, i, 0) ?? A) === E) return;
		const s = this._$AH, e = t === A && s !== A || t.capture !== s.capture || t.once !== s.once || t.passive !== s.passive, h = t !== A && (s === A || e);
		e && this.element.removeEventListener(this.name, this, s), h && this.element.addEventListener(this.name, this, t), this._$AH = t;
	}
	handleEvent(t) {
		"function" == typeof this._$AH ? this._$AH.call(this.options?.host ?? this.element, t) : this._$AH.handleEvent(t);
	}
};
var Z = class {
	constructor(t, i, s) {
		this.element = t, this.type = 6, this._$AN = void 0, this._$AM = i, this.options = s;
	}
	get _$AU() {
		return this._$AM._$AU;
	}
	_$AI(t) {
		M(this, t);
	}
};
var B = t$2.litHtmlPolyfillSupport;
B?.(S, k), (t$2.litHtmlVersions ??= []).push("3.3.3");
var D = (t, i, s) => {
	const e = s?.renderBefore ?? i;
	let h = e._$litPart$;
	if (void 0 === h) {
		const t = s?.renderBefore ?? null;
		e._$litPart$ = h = new k(i.insertBefore(c(), t), t, void 0, s ?? {});
	}
	return h._$AI(t), h;
};
// node_modules/.deno/lit-element@4.2.2/node_modules/lit-element/lit-element.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/ var s = globalThis;
var i = class extends y$1 {
	constructor() {
		super(...arguments), this.renderOptions = { host: this }, this._$Do = void 0;
	}
	createRenderRoot() {
		const t = super.createRenderRoot();
		return this.renderOptions.renderBefore ??= t.firstChild, t;
	}
	update(t) {
		const r = this.render();
		this.hasUpdated || (this.renderOptions.isConnected = this.isConnected), super.update(t), this._$Do = D(r, this.renderRoot, this.renderOptions);
	}
	connectedCallback() {
		super.connectedCallback(), this._$Do?.setConnected(!0);
	}
	disconnectedCallback() {
		super.disconnectedCallback(), this._$Do?.setConnected(!1);
	}
	render() {
		return E;
	}
};
i._$litElement$ = !0, i["finalized"] = !0, s.litElementHydrateSupport?.({ LitElement: i });
var o$1 = s.litElementPolyfillSupport;
o$1?.({ LitElement: i });
(s.litElementVersions ??= []).push("4.2.2");
// node_modules/.deno/@lit+reactive-element@2.1.2/node_modules/@lit/reactive-element/decorators/custom-element.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/
var t$1 = (t) => (e, o) => {
	void 0 !== o ? o.addInitializer(() => {
		customElements.define(t, e);
	}) : customElements.define(t, e);
};
// node_modules/.deno/@lit+reactive-element@2.1.2/node_modules/@lit/reactive-element/decorators/property.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/ var o = {
	attribute: !0,
	type: String,
	converter: u$1,
	reflect: !1,
	hasChanged: f$1
};
var r$1 = (t = o, e, r) => {
	const { kind: n, metadata: i } = r;
	let s = globalThis.litPropertyMetadata.get(i);
	if (void 0 === s && globalThis.litPropertyMetadata.set(i, s = /* @__PURE__ */ new Map()), "setter" === n && ((t = Object.create(t)).wrapped = !0), s.set(r.name, t), "accessor" === n) {
		const { name: o } = r;
		return {
			set(r) {
				const n = e.get.call(this);
				e.set.call(this, r), this.requestUpdate(o, n, t, !0, r);
			},
			init(e) {
				return void 0 !== e && this.C(o, void 0, t, e), e;
			}
		};
	}
	if ("setter" === n) {
		const { name: o } = r;
		return function(r) {
			const n = this[o];
			e.call(this, r), this.requestUpdate(o, n, t, !0, r);
		};
	}
	throw Error("Unsupported decorator location: " + n);
};
function n(t) {
	return (e, o) => "object" == typeof o ? r$1(t, e, o) : ((t, e, o) => {
		const r = e.hasOwnProperty(o);
		return e.constructor.createProperty(o, t), r ? Object.getOwnPropertyDescriptor(e, o) : void 0;
	})(t, e, o);
}
// node_modules/.deno/@lit+reactive-element@2.1.2/node_modules/@lit/reactive-element/decorators/state.js
/**
* @license
* Copyright 2017 Google LLC
* SPDX-License-Identifier: BSD-3-Clause
*/ function r(r) {
	return n({
		...r,
		state: !0,
		attribute: !1
	});
}
// lib/index.ts
function escapeXml(unsafe) {
	return unsafe.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&apos;");
}
// lib/penates.ts
/** The text in the language of the page. */
var t = (en, fr) => document.documentElement.lang.startsWith("fr") ? fr : en;
var data = document.getElementById("diarium-data");
var ICONS = data?.dataset.icons ?? "";
var LIMIT_MB = Number(data?.dataset.limit ?? 4);
if (data?.dataset.user) window.rusticalUser = JSON.parse(data.dataset.user);
var icon = (name) => b`<svg class="icon" aria-hidden="true">${w`<use href="${ICONS}#${name}"></use>`}</svg>`;
function alertBox(message) {
	return message ? b`<div class="alert" role="alert">${icon("triangle-exclamation-point")}<div class="alert__body">${message}</div></div>` : A;
}
function frame(o) {
	return b`
    <dialog class="dialog" id=${o.id} aria-labelledby="${o.id}-title" @close=${o.onClose}>
      <div class="dialog__head">
        <h2 class="dialog__title" id="${o.id}-title">${o.title}</h2>
        <button class="icon-btn" type="button" commandfor=${o.id} command="close" aria-label=${t("Close", "Fermer")}>${icon("x")}</button>
      </div>
      <form novalidate @submit=${o.onSubmit}>
        <div class="dialog__body"><div class="form">${o.body}</div></div>
        <div class="dialog__actions">
          <button class="btn btn--ghost" type="button" commandfor=${o.id} command="close">${t("Cancel", "Annuler")}</button>
          <button class="btn btn--primary" type="submit" ?disabled=${o.disabled}>${o.submit}</button>
        </div>
      </form>
    </dialog>`;
}
function textField(label, name, value = "", help = A, placeholder = "") {
	return b`<label class="field"><span class="field__label">${label}</span>
    <input class="text-field" name=${name} ?autofocus=${name === "name"} .defaultValue=${value} placeholder=${placeholder}>
    ${help === A ? A : b`<span class="field__help">${help}</span>`}</label>`;
}
function ownerField(user) {
	const groups = window.rusticalUser.memberships;
	return b`<label class="field"><span class="field__label">${t("Belongs to", "Appartient à")}</span><span class="select-wrap">
    <select class="select" name="owner"><option value=${user}>${t("You", "Vous")}</option>
      ${groups.map((g) => b`<option value=${g}>${g}${t(", shared with the group", ", partagé avec le groupe")}</option>`)}
    </select></span><span class="field__help">${t("This can't be changed later.", "Ce choix est définitif.")}</span></label>`;
}
var COLORS = [
	[
		"Red",
		"#ff3b30",
		"Rouge"
	],
	[
		"Orange",
		"#ff9500",
		"Orange"
	],
	[
		"Yellow",
		"#ffcc00",
		"Jaune"
	],
	[
		"Green",
		"#34c759",
		"Vert"
	],
	[
		"Teal",
		"#30b0c7",
		"Turquoise"
	],
	[
		"Blue",
		"#007aff",
		"Bleu"
	],
	[
		"Indigo",
		"#5856d6",
		"Indigo"
	],
	[
		"Purple",
		"#af52de",
		"Violet"
	],
	[
		"Pink",
		"#ff2d55",
		"Rose"
	],
	[
		"Brown",
		"#a2845e",
		"Marron"
	],
	[
		"Gray",
		"#8e8e93",
		"Gris"
	],
	[
		"None",
		"",
		"Aucune"
	]
];
var rgb = (hex) => [
	1,
	3,
	5
].map((i) => parseInt(hex.slice(i, i + 2), 16));
function colorName(color) {
	if (!/^#[0-9a-f]{6}/i.test(color)) return "None";
	const want = rgb(color);
	const distance = (hex) => rgb(hex).reduce((sum, c, i) => sum + (c - want[i]) ** 2, 0);
	return COLORS.filter(([, hex]) => hex).reduce((a, b) => distance(b[1]) < distance(a[1]) ? b : a)[0];
}
function colorField(value, pick) {
	const current = colorName(value);
	return b`<fieldset><legend class="field__label">${t("Color in calendar apps", "Couleur dans les applications")}</legend><div class="swatches">
    ${COLORS.map(([name, hex, fr]) => b`<button type="button" class="swatch swatch--${name.toLowerCase()}"
      aria-pressed=${String(name === current)} @click=${() => pick(hex)}><i></i>${t(name, fr)}</button>`)}
  </div></fieldset>`;
}
function holdsField(components) {
	const all = [
		["VEVENT", t("Events", "Événements")],
		["VTODO", t("Tasks", "Tâches")],
		["VJOURNAL", t("Journal entries", "Entrées de journal")]
	];
	return b`<fieldset><legend class="field__label">${t("Can hold", "Peut contenir")}</legend><div class="checks">
    ${all.map(([id, label]) => b`<label class="check-row">
      <input class="checkbox" type="checkbox" name="comp" value=${id} .defaultChecked=${components.has(id)}>${label}</label>`)}
  </div></fieldset>`;
}
function timezoneField(timezones, selected) {
	return b`<label class="field"><span class="field__label">${t("Time zone", "Fuseau horaire")}</span><span class="select-wrap">
    <select class="select" name="tz">
      <option value="">${t("No time zone", "Aucun fuseau horaire")}</option>
      ${timezones.map((tz) => b`<option value=${tz} .defaultSelected=${tz === selected}>${tz}</option>`)}
    </select></span><span class="field__help">${t("Used for events that don't name one.", "Pour les événements qui n'en indiquent pas.")}</span></label>`;
}
var more = (body) => b`<details class="tech"><summary>${icon("chevron-right")}${t("More options", "Plus d'options")}</summary><div class="form">${body}</div></details>`;
var field = (form, name) => String(new FormData(form).get(name) ?? "").trim();
async function reason(response) {
	if (response.status === 413) return t(`The file is too large. Diarium takes files up to ${LIMIT_MB} MB.`, `Le fichier est trop gros. Diarium accepte les fichiers jusqu'à ${LIMIT_MB} Mo.`);
	const text = (await response.text()).trim();
	if (text && !text.startsWith("<") && text.length < 300) return text;
	return t(`That didn't work (error ${response.status}).`, `Cela n'a pas fonctionné (erreur ${response.status}).`);
}
function reloadWith(toast) {
	sessionStorage.setItem("diarium-toast", JSON.stringify({ text: toast }));
	window.location.reload();
}
// \0@oxc-project+runtime@0.156.0/helpers/esm/decorate.js
function __decorate(decorators, target, key, desc) {
	var c = arguments.length, r = c < 3 ? target : desc === null ? desc = Object.getOwnPropertyDescriptor(target, key) : desc, d;
	if (typeof Reflect === "object" && typeof Reflect.decorate === "function") r = Reflect.decorate(decorators, target, key, desc);
	else for (var i = decorators.length - 1; i >= 0; i--) if (d = decorators[i]) r = (c < 3 ? d(r) : c > 3 ? d(target, key, r) : d(target, key)) || r;
	return c > 3 && r && Object.defineProperty(target, key, r), r;
}
// lib/create-addressbook-form.ts
var CreateAddressbookForm = class CreateAddressbookForm extends i {
	constructor(..._args) {
		super(..._args);
		this.error = "";
		this.user = "";
		this.principal = "";
		this.addr_id = "";
		this.displayname = "";
		this.description = "";
	}
	createRenderRoot() {
		return this;
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.error = "";
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("New address book", "Nouveau carnet d'adresses"),
			submit: t("Create address book", "Créer le carnet d'adresses"),
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        ${textField(t("Name", "Nom"), "name", "", void 0, t("Family", "Famille"))}
        ${ownerField(this.user)}
        ${textField(t("Description (optional)", "Description (facultative)"), "description")}`
		});
	}
	async submit(e) {
		e.preventDefault();
		const form = e.target;
		this.principal = field(form, "owner");
		this.addr_id = self.crypto.randomUUID();
		this.displayname = field(form, "name");
		this.description = field(form, "description");
		if (!this.displayname) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		let response = await fetch(`/carddav/principal/${this.principal || this.user}/${this.addr_id}`, {
			method: "MKCOL",
			headers: { "Content-Type": "application/xml" },
			body: `
      <mkcol xmlns="DAV:" xmlns:CARD="urn:ietf:params:xml:ns:carddav">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CARD:addressbook-description>${escapeXml(this.description)}</CARD:addressbook-description>` : ""}
          </prop>
        </set>
      </mkcol>
      `
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			return;
		}
		reloadWith(`${this.displayname} ${t("created", "créé")}`);
	}
};
__decorate([n({ attribute: "dialog-id" })], CreateAddressbookForm.prototype, "dialogId", void 0);
__decorate([r()], CreateAddressbookForm.prototype, "error", void 0);
__decorate([n()], CreateAddressbookForm.prototype, "user", void 0);
CreateAddressbookForm = __decorate([t$1("create-addressbook-form")], CreateAddressbookForm);
// lib/create-birthday-calendar-form.ts
var CreateBirthdayCalendarForm = class CreateBirthdayCalendarForm extends i {
	constructor(..._args) {
		super(..._args);
		this.error = "";
		this.principal = "";
		this.addr_id = "";
		this.displayname = "";
		this.book = "";
		this.description = "";
		this.color = "#ff2d55";
	}
	createRenderRoot() {
		return this;
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.color = "#ff2d55";
		this.error = "";
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("Make a birthday calendar", "Créer un agenda d'anniversaires"),
			submit: t("Create calendar", "Créer l'agenda"),
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        <p class="muted">${t(`Birthdays and anniversaries from ${this.book} appear in it. It is read only and follows the address book.`, `Les anniversaires du carnet ${this.book} y apparaissent. Il est en lecture seule et suit le carnet d'adresses.`)}</p>
        ${textField(t("Name", "Nom"), "name", this.displayname)}
        ${colorField(this.color, (hex) => this.color = hex)}`
		});
	}
	async submit(e) {
		e.preventDefault();
		this.displayname = field(e.target, "name");
		if (!this.displayname) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		const order = Math.floor(Math.random() * 5e3);
		let response = await fetch(`/caldav/principal/${this.principal}/_birthdays_${this.addr_id}`, {
			method: "MKCOL",
			headers: { "Content-Type": "application/xml" },
			body: `
      <mkcol xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ""}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ""}
            <ICAL:calendar-order>${order}</ICAL:calendar-order>
            <CAL:supported-calendar-component-set>
              <CAL:comp name="VEVENT" />
            </CAL:supported-calendar-component-set>
          </prop>
        </set>
      </mkcol>
      `
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			return;
		}
		reloadWith(`${this.displayname} ${t("created", "créé")}`);
	}
};
__decorate([n({ attribute: "dialog-id" })], CreateBirthdayCalendarForm.prototype, "dialogId", void 0);
__decorate([r()], CreateBirthdayCalendarForm.prototype, "error", void 0);
__decorate([n()], CreateBirthdayCalendarForm.prototype, "principal", void 0);
__decorate([n()], CreateBirthdayCalendarForm.prototype, "addr_id", void 0);
__decorate([n()], CreateBirthdayCalendarForm.prototype, "displayname", void 0);
__decorate([n()], CreateBirthdayCalendarForm.prototype, "book", void 0);
__decorate([r()], CreateBirthdayCalendarForm.prototype, "color", void 0);
CreateBirthdayCalendarForm = __decorate([t$1("create-birthday-calendar-form")], CreateBirthdayCalendarForm);
// lib/timezones.ts
var timezonesPromise = null;
async function getTimezones() {
	timezonesPromise ||= new Promise(async (resolve, reject) => {
		try {
			resolve(await (await fetch("/frontend/_timezones.json")).json());
		} catch (e) {
			reject(e);
		}
	});
	return await timezonesPromise;
}
// lib/create-calendar-form.ts
var CreateCalendarForm = class CreateCalendarForm extends i {
	createRenderRoot() {
		return this;
	}
	constructor() {
		super();
		this.error = "";
		this.user = "";
		this.color = "#007aff";
		this.isSubscription = false;
		this.timezones = [];
		getTimezones().then((timezones) => this.timezones = timezones);
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.color = "#007aff";
		this.isSubscription = false;
		this.error = "";
	}
	render() {
		const kind = (subscription, glyph, label) => b`<button type="button"
      aria-pressed=${String(this.isSubscription === subscription)}
      @click=${() => {
			this.isSubscription = subscription;
			this.error = "";
		}}>${icon(glyph)}${label}</button>`;
		return frame({
			id: this.dialogId,
			title: t("New calendar", "Nouvel agenda"),
			submit: this.isSubscription ? t("Subscribe", "S'abonner") : t("Create calendar", "Créer l'agenda"),
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        <div class="seg seg--2" role="group" aria-label="Type">${kind(false, "calendar", t("Calendar", "Agenda"))}${kind(true, "globe", t("Subscription", "Abonnement"))}</div>
        <div ?hidden=${!this.isSubscription}>${textField(t("Calendar address", "Adresse de l'agenda"), "url", "", t("A link to an .ics file. Your apps download the events from it.", "Un lien vers un fichier .ics. Vos applications y prennent les événements."), "https://")}</div>
        ${textField(t("Name", "Nom"), "name", "", void 0, this.isSubscription ? t("School holidays", "Vacances scolaires") : t("Sports club", "Club de sport"))}
        ${ownerField(this.user)}
        ${textField(t("Description (optional)", "Description (facultative)"), "description")}
        ${colorField(this.color, (hex) => this.color = hex)}
        ${more(b`${holdsField(/* @__PURE__ */ new Set(["VEVENT", "VTODO"]))}${timezoneField(this.timezones, Intl.DateTimeFormat().resolvedOptions().timeZone)}`)}`
		});
	}
	async submit(e) {
		e.preventDefault();
		const form = e.target;
		this.principal = field(form, "owner");
		this.cal_id = self.crypto.randomUUID();
		this.displayname = field(form, "name");
		this.description = field(form, "description");
		this.timezone_id = field(form, "tz");
		this.subscriptionUrl = this.isSubscription ? field(form, "url") : null;
		this.components = new Set(new FormData(form).getAll("comp"));
		if (!this.displayname) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		if (!this.components.size) {
			this.error = t("Choose at least one thing it can hold.", "Choisissez au moins une chose qu'il peut contenir.");
			return;
		}
		if (this.isSubscription && !/^https:\/\/./.test(this.subscriptionUrl)) {
			this.error = t("The address must start with https://", "L'adresse doit commencer par https://");
			return;
		}
		const order = Math.floor(Math.random() * 5e3);
		let response = await fetch(`/caldav/principal/${this.principal || this.user}/${this.cal_id}`, {
			method: "MKCOL",
			headers: { "Content-Type": "application/xml" },
			body: `
      <mkcol xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.timezone_id ? `<CAL:calendar-timezone-id>${escapeXml(this.timezone_id)}</CAL:calendar-timezone-id>` : ""}
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ""}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ""}
            <ICAL:calendar-order>${order}</ICAL:calendar-order>
            ${this.isSubscription && this.subscriptionUrl ? `<CS:source><href>${escapeXml(this.subscriptionUrl)}</href></CS:source>` : ""}
            <CAL:supported-calendar-component-set>
              ${Array.from(this.components.keys()).map((comp) => `<CAL:comp name="${escapeXml(comp)}" />`).join("\n")}
            </CAL:supported-calendar-component-set>
          </prop>
        </set>
      </mkcol>
      `
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			return;
		}
		reloadWith(`${this.displayname} ${t("created", "créé")}`);
	}
};
__decorate([n({ attribute: "dialog-id" })], CreateCalendarForm.prototype, "dialogId", void 0);
__decorate([r()], CreateCalendarForm.prototype, "error", void 0);
__decorate([n()], CreateCalendarForm.prototype, "user", void 0);
__decorate([r()], CreateCalendarForm.prototype, "color", void 0);
__decorate([r()], CreateCalendarForm.prototype, "isSubscription", void 0);
__decorate([r()], CreateCalendarForm.prototype, "timezones", void 0);
CreateCalendarForm = __decorate([t$1("create-calendar-form")], CreateCalendarForm);
// lib/delete-button.ts
var DeleteButton = class DeleteButton extends i {
	constructor() {
		super();
		this.trash = false;
	}
	createRenderRoot() {
		return this;
	}
	render() {
		return b`<button class="delete" @click=${(e) => this._onClick(e)}>${this.trash ? "Trash" : "Delete"}</button>`;
	}
	async _onClick(event) {
		event.preventDefault();
		if (!this.trash && !confirm("Do you want to delete this collection permanently?")) return;
		let response = await fetch(this.href, {
			method: "DELETE",
			headers: { "X-No-Trashbin": this.trash ? "0" : "1" }
		});
		if (response.status < 200 || response.status >= 300) {
			alert("An error occured, look into the console");
			console.error(response);
			return;
		}
		window.location.reload();
	}
};
__decorate([n({ type: Boolean })], DeleteButton.prototype, "trash", void 0);
__decorate([n()], DeleteButton.prototype, "href", void 0);
DeleteButton = __decorate([t$1("delete-button")], DeleteButton);
// lib/edit-addressbook-form.ts
var EditAddressbookForm = class EditAddressbookForm extends i {
	constructor(..._args) {
		super(..._args);
		this.error = "";
		this.principal = "";
		this.addr_id = "";
		this.displayname = "";
		this.description = "";
	}
	createRenderRoot() {
		return this;
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.error = "";
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("Edit address book", "Modifier le carnet d'adresses"),
			submit: t("Save", "Enregistrer"),
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        ${textField(t("Name", "Nom"), "name", this.displayname)}
        ${textField(t("Description (optional)", "Description (facultative)"), "description", this.description)}`
		});
	}
	async submit(e) {
		e.preventDefault();
		const form = e.target;
		this.displayname = field(form, "name");
		this.description = field(form, "description");
		if (!this.displayname) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		let response = await fetch(`/carddav/principal/${this.principal}/${this.addr_id}`, {
			method: "PROPPATCH",
			headers: { "Content-Type": "application/xml" },
			body: `
      <propertyupdate xmlns="DAV:" xmlns:CARD="urn:ietf:params:xml:ns:carddav">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CARD:addressbook-description>${escapeXml(this.description)}</CARD:addressbook-description>` : ""}
          </prop>
        </set>
        <remove>
          <prop>
            ${!this.description ? "<CARD:addressbook-description />" : ""}
          </prop>
        </remove>
      </propertyupdate>
      `
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			return;
		}
		reloadWith(t("Saved", "Enregistré"));
	}
};
__decorate([n({ attribute: "dialog-id" })], EditAddressbookForm.prototype, "dialogId", void 0);
__decorate([r()], EditAddressbookForm.prototype, "error", void 0);
__decorate([n()], EditAddressbookForm.prototype, "principal", void 0);
__decorate([n()], EditAddressbookForm.prototype, "addr_id", void 0);
__decorate([n()], EditAddressbookForm.prototype, "displayname", void 0);
__decorate([n()], EditAddressbookForm.prototype, "description", void 0);
EditAddressbookForm = __decorate([t$1("edit-addressbook-form")], EditAddressbookForm);
// lib/edit-calendar-form.ts
var EditCalendarForm = class EditCalendarForm extends i {
	createRenderRoot() {
		return this;
	}
	constructor() {
		super();
		this.error = "";
		this.displayname = "";
		this.description = "";
		this.timezone_id = "";
		this.color = "";
		this.components = /* @__PURE__ */ new Set();
		this.plain = false;
		this.picked = null;
		this.timezones = [];
		getTimezones().then((timezones) => this.timezones = timezones);
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.picked = null;
		this.error = "";
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("Edit calendar", "Modifier l'agenda"),
			submit: t("Save", "Enregistrer"),
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        ${textField(t("Name", "Nom"), "name", this.displayname)}
        ${textField(t("Description (optional)", "Description (facultative)"), "description", this.description)}
        ${colorField(this.picked ?? this.color, (hex) => this.picked = hex)}
        ${this.plain ? b`${holdsField(this.components)}${timezoneField(this.timezones, this.timezone_id)}` : ""}`
		});
	}
	async submit(e) {
		e.preventDefault();
		const form = e.target;
		this.displayname = field(form, "name");
		this.description = field(form, "description");
		if (this.plain) {
			this.timezone_id = field(form, "tz");
			this.components = new Set(new FormData(form).getAll("comp"));
		}
		this.color = this.picked ?? this.color;
		if (!this.displayname) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		if (!this.components.size) {
			this.error = t("Choose at least one thing it can hold.", "Choisissez au moins une chose qu'il peut contenir.");
			return;
		}
		let response = await fetch(`/caldav/principal/${this.principal}/${this.cal_id}`, {
			method: "PROPPATCH",
			headers: { "Content-Type": "application/xml" },
			body: `
      <propertyupdate xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.timezone_id ? `<CAL:calendar-timezone-id>${escapeXml(this.timezone_id)}</CAL:calendar-timezone-id>` : ""}
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ""}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ""}
            <CAL:supported-calendar-component-set>
              ${Array.from(this.components.keys()).map((comp) => `<CAL:comp name="${escapeXml(comp)}" />`).join("\n")}
            </CAL:supported-calendar-component-set>
          </prop>
        </set>
        <remove>
          <prop>
            ${!this.timezone_id ? `<CAL:calendar-timezone-id />` : ""}
            ${!this.description ? "<CAL:calendar-description />" : ""}
            ${!this.color ? "<ICAL:calendar-color />" : ""}
          </prop>
        </remove>
      </propertyupdate>
      `
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			return;
		}
		reloadWith(t("Saved", "Enregistré"));
	}
};
__decorate([n({ attribute: "dialog-id" })], EditCalendarForm.prototype, "dialogId", void 0);
__decorate([r()], EditCalendarForm.prototype, "error", void 0);
__decorate([n()], EditCalendarForm.prototype, "principal", void 0);
__decorate([n()], EditCalendarForm.prototype, "cal_id", void 0);
__decorate([n()], EditCalendarForm.prototype, "displayname", void 0);
__decorate([n()], EditCalendarForm.prototype, "description", void 0);
__decorate([n()], EditCalendarForm.prototype, "timezone_id", void 0);
__decorate([n()], EditCalendarForm.prototype, "color", void 0);
__decorate([n({ converter: {
	fromAttribute: (value, _type) => new Set(value ? JSON.parse(value) : []),
	toAttribute: (value, _type) => JSON.stringify(value)
} })], EditCalendarForm.prototype, "components", void 0);
__decorate([n({ type: Boolean })], EditCalendarForm.prototype, "plain", void 0);
__decorate([r()], EditCalendarForm.prototype, "picked", void 0);
__decorate([r()], EditCalendarForm.prototype, "timezones", void 0);
EditCalendarForm = __decorate([t$1("edit-calendar-form")], EditCalendarForm);
// lib/import-addressbook-form.ts
var ImportAddressbookForm = class ImportAddressbookForm extends i {
	constructor(..._args) {
		super(..._args);
		this.error = "";
		this.user = "";
		this.file = null;
		this.busy = false;
		this.name = "";
	}
	createRenderRoot() {
		return this;
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.file = null;
		this.name = "";
		this.error = "";
	}
	tooLarge() {
		return this.file && this.file.size > LIMIT_MB * 1e6;
	}
	async choose(e) {
		this.error = "";
		this.file = e.target.files?.[0] ?? null;
		if (this.tooLarge()) this.error = t(`${this.file.name} is ${(this.file.size / 1e6).toFixed(1)} MB, and Diarium takes files up to ${LIMIT_MB} MB. Export one address book at a time and import each file.`, `${this.file.name} fait ${(this.file.size / 1e6).toFixed(1).replace(".", ",")} Mo, et Diarium accepte les fichiers jusqu'à ${LIMIT_MB} Mo. Exportez un seul carnet d'adresses à la fois et importez chaque fichier.`);
		this.requestUpdate();
		await this.updateComplete;
		const input = this.querySelector("input[name=name]");
		if (input && this.name) input.value = this.name;
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("Import contacts", "Importer des contacts"),
			submit: t("Import", "Importer"),
			disabled: !this.file || this.tooLarge() || this.busy,
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        <label class="file">${icon("file-up")}<span><strong>${t("Choose a .vcf file", "Choisir un fichier .vcf")}</strong><span class="help">${t(`Up to ${LIMIT_MB} MB`, `Jusqu'à ${LIMIT_MB} Mo`)}</span>
          <input type="file" accept="text/vcard,.vcf" @change=${(e) => this.choose(e)}></span></label>
        ${textField(t("Name", "Nom"), "name", "", t("Contact files don't carry a name, so choose one.", "Un fichier de contacts n'a pas de nom, choisissez-en un."))}
        ${ownerField(this.user)}
        <p class="note">${icon("info")}<span>${t("This always makes a new address book. It never changes one you already have.", "Ceci crée toujours un nouveau carnet d'adresses, sans jamais modifier ceux que vous avez déjà.")}</span></p>`
		});
	}
	async submit(e) {
		e.preventDefault();
		if (!this.file || this.tooLarge()) return;
		const form = e.target;
		const name = field(form, "name");
		if (!name) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		const url = `/carddav/principal/${field(form, "owner")}/${self.crypto.randomUUID()}`;
		this.busy = true;
		const response = await fetch(url, {
			method: "IMPORT",
			headers: { "Content-Type": "text/vcard" },
			body: this.file
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			this.busy = false;
			return;
		}
		if (name) {
			const named = await fetch(url, {
				method: "PROPPATCH",
				headers: { "Content-Type": "application/xml" },
				body: `<propertyupdate xmlns="DAV:"><set><prop><displayname>${escapeXml(name)}</displayname></prop></set></propertyupdate>`
			});
			if (named.status >= 400) console.error("naming the import failed", named.status);
		}
		reloadWith(name ? `${name} ${t("imported", "importé")}` : t("Imported", "Importé"));
	}
};
__decorate([n({ attribute: "dialog-id" })], ImportAddressbookForm.prototype, "dialogId", void 0);
__decorate([r()], ImportAddressbookForm.prototype, "error", void 0);
__decorate([n()], ImportAddressbookForm.prototype, "user", void 0);
__decorate([r()], ImportAddressbookForm.prototype, "file", void 0);
__decorate([r()], ImportAddressbookForm.prototype, "busy", void 0);
ImportAddressbookForm = __decorate([t$1("import-addressbook-form")], ImportAddressbookForm);
// lib/import-calendar-form.ts
var ImportCalendarForm = class ImportCalendarForm extends i {
	constructor(..._args) {
		super(..._args);
		this.error = "";
		this.user = "";
		this.file = null;
		this.busy = false;
		this.name = "";
	}
	createRenderRoot() {
		return this;
	}
	reset(e) {
		e.target.querySelector("form")?.reset();
		this.file = null;
		this.name = "";
		this.error = "";
	}
	tooLarge() {
		return this.file && this.file.size > LIMIT_MB * 1e6;
	}
	async choose(e) {
		this.error = "";
		this.file = e.target.files?.[0] ?? null;
		this.name = "";
		if (this.file && this.file.size <= LIMIT_MB * 1e6) this.name = (await this.file.text()).match(/^X-WR-CALNAME[^:\r\n]*:(.*)$/m)?.[1].trim() ?? "";
		if (this.tooLarge()) this.error = t(`${this.file.name} is ${(this.file.size / 1e6).toFixed(1)} MB, and Diarium takes files up to ${LIMIT_MB} MB. Export one calendar at a time and import each file.`, `${this.file.name} fait ${(this.file.size / 1e6).toFixed(1).replace(".", ",")} Mo, et Diarium accepte les fichiers jusqu'à ${LIMIT_MB} Mo. Exportez un seul agenda à la fois et importez chaque fichier.`);
		this.requestUpdate();
		await this.updateComplete;
		const input = this.querySelector("input[name=name]");
		if (input && this.name) input.value = this.name;
	}
	render() {
		return frame({
			id: this.dialogId,
			title: t("Import a calendar", "Importer un agenda"),
			submit: t("Import", "Importer"),
			disabled: !this.file || this.tooLarge() || this.busy,
			onSubmit: (e) => this.submit(e),
			onClose: (e) => this.reset(e),
			body: b`
        ${alertBox(this.error)}
        <label class="file">${icon("file-up")}<span><strong>${t("Choose an .ics file", "Choisir un fichier .ics")}</strong><span class="help">${t(`Up to ${LIMIT_MB} MB`, `Jusqu'à ${LIMIT_MB} Mo`)}</span>
          <input type="file" accept="text/calendar,.ics" @change=${(e) => this.choose(e)}></span></label>
        ${textField(t("Name", "Nom"), "name", "", t("Filled in from the file when it has one.", "Repris du fichier quand il en a un."))}
        ${ownerField(this.user)}
        <p class="note">${icon("info")}<span>${t("This always makes a new calendar. It never changes one you already have.", "Ceci crée toujours un nouvel agenda, sans jamais modifier ceux que vous avez déjà.")}</span></p>`
		});
	}
	async submit(e) {
		e.preventDefault();
		if (!this.file || this.tooLarge()) return;
		const form = e.target;
		const name = field(form, "name");
		const url = `/caldav/principal/${field(form, "owner")}/${self.crypto.randomUUID()}`;
		this.busy = true;
		const response = await fetch(url, {
			method: "IMPORT",
			headers: { "Content-Type": "text/calendar" },
			body: this.file
		});
		if (response.status >= 400) {
			this.error = await reason(response);
			this.busy = false;
			return;
		}
		if (name) {
			const named = await fetch(url, {
				method: "PROPPATCH",
				headers: { "Content-Type": "application/xml" },
				body: `<propertyupdate xmlns="DAV:"><set><prop><displayname>${escapeXml(name)}</displayname></prop></set></propertyupdate>`
			});
			if (named.status >= 400) console.error("naming the import failed", named.status);
		}
		reloadWith(name ? `${name} ${t("imported", "importé")}` : t("Imported", "Importé"));
	}
};
__decorate([n({ attribute: "dialog-id" })], ImportCalendarForm.prototype, "dialogId", void 0);
__decorate([r()], ImportCalendarForm.prototype, "error", void 0);
__decorate([n()], ImportCalendarForm.prototype, "user", void 0);
__decorate([r()], ImportCalendarForm.prototype, "file", void 0);
__decorate([r()], ImportCalendarForm.prototype, "busy", void 0);
ImportCalendarForm = __decorate([t$1("import-calendar-form")], ImportCalendarForm);
// lib/generate-app-token-form.ts
var GenerateAppTokenForm = class GenerateAppTokenForm extends i {
	constructor(..._args) {
		super(..._args);
		this.user = "";
		this.token = "";
		this.error = "";
		this.name = "";
	}
	createRenderRoot() {
		return this;
	}
	async onSubmit(e) {
		e.preventDefault();
		const form = e.target;
		this.name = field(form, "name");
		if (!this.name) {
			this.error = t("Give it a name.", "Donnez-lui un nom.");
			return;
		}
		const res = await fetch(`/frontend/user/${this.user}/app_token`, {
			method: "POST",
			body: new URLSearchParams({ name: this.name })
		});
		if (!res.ok) {
			this.error = await reason(res);
			return;
		}
		this.token = await res.text();
		this.querySelector("#new-token")?.close();
		await this.updateComplete;
		this.querySelector("#token-secret")?.showModal();
	}
	async copy(e, text) {
		const button = e.currentTarget;
		await navigator.clipboard.writeText(text);
		button.querySelector("span").textContent = t("Copied", "Copié");
	}
	secret(label, value) {
		return b`<div class="field"><span class="field__label">${label}</span><div class="copy"><code>${value}</code>
      <button class="btn btn--ghost" type="button" @click=${(e) => this.copy(e, value)}>${icon("copy")}<span>${t("Copy", "Copier")}</span></button></div></div>`;
	}
	render() {
		return b`
      ${frame({
			id: "new-token",
			title: t("New app token", "Nouveau jeton d'application"),
			submit: t("Create token", "Créer le jeton"),
			onSubmit: (e) => this.onSubmit(e),
			onClose: (e) => {
				e.target.querySelector("form")?.reset();
				this.error = "";
			},
			body: b`${alertBox(this.error)}${textField(t("Device or app", "Appareil ou application"), "name", "", t("So you can tell it apart later.", "Pour le reconnaître plus tard."), t("Thunderbird on the laptop", "Thunderbird sur le portable"))}`
		})}
      <dialog class="dialog" id="token-secret" closedby="none" aria-labelledby="token-secret-title" @cancel=${(e) => e.preventDefault()}>
        <div class="dialog__head"><h2 class="dialog__title" id="token-secret-title">${t("Copy your token now", "Copiez votre jeton maintenant")}</h2></div>
        <div class="dialog__body"><div class="form">
          <p class="muted">${t(`You won't see the token for ${this.name} again. If you lose it, revoke it and make another.`, `Vous ne reverrez plus le jeton de ${this.name}. Si vous le perdez, révoquez-le et créez-en un autre.`)}</p>
          ${this.secret(t("App token", "Jeton d'application"), this.token)}
          ${this.secret(t("User name", "Nom d'utilisateur"), this.user)}
        </div></div>
        <div class="dialog__actions"><button class="btn btn--primary" type="button" @click=${() => location.reload()}>${t("I've copied it", "Je l'ai copié")}</button></div>
      </dialog>`;
	}
};
__decorate([n()], GenerateAppTokenForm.prototype, "user", void 0);
__decorate([r()], GenerateAppTokenForm.prototype, "token", void 0);
__decorate([r()], GenerateAppTokenForm.prototype, "error", void 0);
GenerateAppTokenForm = __decorate([t$1("generate-app-token-form")], GenerateAppTokenForm);
export { CreateAddressbookForm, CreateBirthdayCalendarForm, CreateCalendarForm, DeleteButton, EditAddressbookForm, EditCalendarForm, GenerateAppTokenForm, ImportAddressbookForm, ImportCalendarForm };
