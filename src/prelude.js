// The `pm` object of wapi scripts (a small, Postman-like subset). Input: __input (JSON text),
// the script: __src. __run() returns the outcome as JSON text.
"use strict";
var __in = JSON.parse(__input);
var __out = { logs: [], tests: [], set: [], request: null, error: null, line: null };

function __str(v) {
  if (typeof v === "string") return v;
  if (v === undefined) return "undefined";
  if (v instanceof Error) return v.message;
  try { return JSON.stringify(v); } catch (e) { return String(v); }
}

var console = {};
["log", "info", "warn", "error", "debug"].forEach(function (lvl) {
  console[lvl] = function () {
    __out.logs.push([lvl === "debug" ? "log" : lvl, Array.prototype.map.call(arguments, __str).join(" ")]);
  };
});

var __vars = Object.assign({}, __in.vars || {});
var __varApi = {
  get: function (k) { return Object.prototype.hasOwnProperty.call(__vars, k) ? __vars[k] : undefined; },
  set: function (k, v) {
    v = v === undefined || v === null ? "" : typeof v === "string" ? v : JSON.stringify(v);
    __vars[k] = v;
    __out.set.push([String(k), v]);
  },
  unset: function (k) { delete __vars[k]; __out.set.push([String(k), null]); },
  has: function (k) { return Object.prototype.hasOwnProperty.call(__vars, k); },
  toObject: function () { return Object.assign({}, __vars); },
  replaceIn: function (s) {
    return String(s).replace(/\{\{\s*([^{}\s]+)\s*\}\}/g, function (m, n) {
      return Object.prototype.hasOwnProperty.call(__vars, n) ? __vars[n] : m;
    });
  },
};

function __headers(list) {
  var low = function (k) { return String(k).toLowerCase(); };
  return {
    get: function (k) { var h = list.find(function (h) { return low(h.key) === low(k); }); return h ? h.value : undefined; },
    has: function (k) { return this.get(k) !== undefined; },
    add: function (h) { list.push({ key: String(h.key), value: String(h.value) }); },
    upsert: function (h) {
      var x = list.find(function (e) { return low(e.key) === low(h.key); });
      if (x) x.value = String(h.value); else this.add(h);
    },
    remove: function (k) { for (var i = list.length - 1; i >= 0; i--) if (low(list[i].key) === low(k)) list.splice(i, 1); },
    toObject: function () { var o = {}; list.forEach(function (h) { o[h.key] = h.value; }); return o; },
    each: function (f) { list.forEach(f); },
    all: function () { return list.slice(); },
  };
}

function __fail(msg) { var e = new Error(msg); e.name = "AssertionError"; throw e; }

function __expect(v, neg) {
  var e = {};
  var check = function (ok, what) { if (neg ? ok : !ok) __fail("expected " + __str(v) + (neg ? " not " : " ") + what); };
  var same = function (a, b) { return JSON.stringify(a) === JSON.stringify(b); };
  ["to", "be", "been", "is", "that", "which", "and", "has", "have", "with", "at", "of", "same", "does", "deep", "itself"].forEach(function (w) {
    Object.defineProperty(e, w, { get: function () { return e; } });
  });
  Object.defineProperty(e, "not", { get: function () { return __expect(v, !neg); } });
  var getter = function (name, ok, what) { Object.defineProperty(e, name, { get: function () { check(ok(), what); return e; } }); };
  getter("ok", function () { return !!v; }, "to be truthy");
  getter("true", function () { return v === true; }, "to be true");
  getter("false", function () { return v === false; }, "to be false");
  getter("null", function () { return v === null; }, "to be null");
  getter("undefined", function () { return v === undefined; }, "to be undefined");
  getter("exist", function () { return v !== null && v !== undefined; }, "to exist");
  getter("empty", function () {
    return v === "" || (Array.isArray(v) && v.length === 0) || (v && typeof v === "object" && Object.keys(v).length === 0);
  }, "to be empty");
  e.equal = e.equals = e.eq = function (x) { check(v === x, "to equal " + __str(x)); return e; };
  e.eql = function (x) { check(same(v, x), "to deeply equal " + __str(x)); return e; };
  e.include = e.includes = e.contain = e.contains = function (x) {
    var ok;
    if (typeof v === "string" || Array.isArray(v)) ok = Array.isArray(v) ? v.some(function (i) { return same(i, x); }) : v.indexOf(x) >= 0;
    else if (v && typeof v === "object" && x && typeof x === "object") ok = Object.keys(x).every(function (k) { return same(v[k], x[k]); });
    else ok = false;
    check(ok, "to include " + __str(x));
    return e;
  };
  e.above = e.gt = e.greaterThan = function (x) { check(v > x, "to be above " + x); return e; };
  e.below = e.lt = e.lessThan = function (x) { check(v < x, "to be below " + x); return e; };
  e.least = e.gte = function (x) { check(v >= x, "to be at least " + x); return e; };
  e.most = e.lte = function (x) { check(v <= x, "to be at most " + x); return e; };
  e.within = function (a, b) { check(v >= a && v <= b, "to be within " + a + ".." + b); return e; };
  e.a = e.an = function (t) {
    t = String(t).toLowerCase();
    var ok = t === "array" ? Array.isArray(v) : t === "null" ? v === null : t === "object" ? v !== null && typeof v === "object" && !Array.isArray(v) : typeof v === t;
    check(ok, "to be a " + t);
    return e;
  };
  e.property = function (k, val) {
    check(v !== null && v !== undefined && Object.prototype.hasOwnProperty.call(Object(v), k), "to have property " + k);
    if (arguments.length > 1) check(same(v[k], val), "to have property " + k + " = " + __str(val));
    return e;
  };
  e.lengthOf = e.length = function (n) { check(v !== null && v !== undefined && v.length === n, "to have length " + n); return e; };
  e.match = function (re) { check(re.test(String(v)), "to match " + re); return e; };
  e.oneOf = function (arr) { check(arr.some(function (i) { return same(i, v); }), "to be one of " + __str(arr)); return e; };
  e.keys = function () {
    var ks = Array.isArray(arguments[0]) ? arguments[0] : Array.prototype.slice.call(arguments);
    check(v && ks.every(function (k) { return Object.prototype.hasOwnProperty.call(v, k); }), "to have keys " + __str(ks));
    return e;
  };
  return e;
}

var pm = {
  info: { eventName: __in.phase, requestName: (__in.request && __in.request.name) || "" },
  environment: __varApi,
  variables: __varApi,
  globals: __varApi,
  collectionVariables: __varApi,
  expect: function (v) { return __expect(v, false); },
  test: function (name, fn) {
    try {
      fn();
      __out.tests.push({ name: String(name), ok: true });
    } catch (e) {
      __out.tests.push({ name: String(name), ok: false, error: __str(e) });
    }
  },
};

if (__in.request && __in.request.method) {
  var __rq = __in.request;
  pm.request = {
    method: __rq.method,
    url: __rq.url,
    headers: __headers(__rq.headers),
    body: { mode: __rq.body.mode, raw: __rq.body.raw },
  };
}

if (__in.response) {
  var __rs = __in.response;
  var __json;
  pm.response = {
    code: __rs.code,
    status: __rs.status,
    responseTime: __rs.responseTime,
    responseSize: __rs.responseSize,
    headers: __headers(__rs.headers),
    text: function () { return __rs.body; },
    json: function () { if (__json === undefined) __json = JSON.parse(__rs.body); return __json; },
  };
  var __is = function (ok, what) { if (!ok) __fail("expected response " + what + " but got " + __rs.code + " " + __rs.status); };
  var __to = {
    have: {
      status: function (c) {
        if (typeof c === "number") __is(__rs.code === c, "status " + c);
        else __is(__rs.status === c, "status " + c);
      },
      header: function (k, val) {
        var h = pm.response.headers.get(k);
        if (h === undefined) __fail("expected response to have header " + k);
        if (arguments.length > 1 && h !== String(val)) __fail("expected header " + k + " = " + val + " but got " + h);
      },
      jsonBody: function (k) {
        var j = pm.response.json();
        if (k !== undefined && !(j && Object.prototype.hasOwnProperty.call(j, k))) __fail("expected JSON body to have " + k);
      },
      body: function (s) { if (__rs.body.indexOf(s) < 0) __fail("expected body to include " + __str(s)); },
    },
    be: {},
  };
  [["ok", function (c) { return c >= 200 && c < 300; }], ["success", function (c) { return c >= 200 && c < 300; }],
   ["redirection", function (c) { return c >= 300 && c < 400; }], ["clientError", function (c) { return c >= 400 && c < 500; }],
   ["serverError", function (c) { return c >= 500; }], ["error", function (c) { return c >= 400; }],
   ["notFound", function (c) { return c === 404; }], ["unauthorized", function (c) { return c === 401; }],
   ["forbidden", function (c) { return c === 403; }], ["created", function (c) { return c === 201; }]].forEach(function (p) {
    Object.defineProperty(__to.be, p[0], { get: function () { __is(p[1](__rs.code), "to be " + p[0]); return true; } });
  });
  pm.response.to = __to;
}

function __run() {
  try {
    var f = new Function("pm", "console", __src);
    f(pm, console);
  } catch (e) {
    __out.error = (e && e.name && e.name !== "Error" ? e.name + ": " : "") + __str(e);
    // the script's own lines: "<input>:LINE:COL", two lines after the Function header
    var m = e && typeof e.stack === "string" && /<input>:(\d+)/.exec(e.stack);
    if (m && +m[1] > 2) __out.line = +m[1] - 2;
  }
  if (pm.request) {
    __out.request = {
      method: String(pm.request.method),
      url: String(pm.request.url),
      headers: pm.request.headers.all().map(function (h) { return { key: String(h.key), value: String(h.value) }; }),
      body: pm.request.body ? String(pm.request.body.raw) : null,
    };
  }
  return JSON.stringify(__out);
}
