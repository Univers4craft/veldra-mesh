// Pont vers Veldra Mesh : à copier tel quel (voir le chapitre 6 du guide
// « Comment créer mon plugin »). Chargez-le avant votre propre script.
var Veldra = (function () {
  var next = 1;
  var waiting = {};
  var listeners = {};
  window.addEventListener('message', function (e) {
    if (e.source !== window.parent) return;
    var m = e.data;
    if (!m || m.veldra !== 1) return;
    if (m.event) {
      (listeners[m.event] || []).forEach(function (f) { f(m.data); });
      return;
    }
    var w = waiting[m.id];
    if (!w) return;
    delete waiting[m.id];
    if (m.error) w.reject(new Error(m.error)); else w.resolve(m.result);
  });
  function call(method, params) {
    return new Promise(function (resolve, reject) {
      var id = next++;
      waiting[id] = { resolve: resolve, reject: reject };
      window.parent.postMessage({ veldra: 1, id: id, method: method, params: params || {} }, '*');
    });
  }
  function on(event, fn) {
    (listeners[event] = listeners[event] || []).push(fn);
  }
  return { call: call, on: on };
})();
