//! The engine as a page uses it: language, built ins, the page model, limits and safety.

use super::interp::{Interp, Limits, Value};
use super::web::Web;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// Scripts need the stack a page thread has.
pub fn on_page_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(super::STACK).spawn(f).unwrap().join().unwrap()
}

pub fn page(html: &str) -> Interp {
    Interp::new(html, Web::default(), Limits::default(), Arc::new(AtomicBool::new(false)))
}

/// Runs each script and compares the text of `r`, which the script sets.
fn all(cases: &'static [(&'static str, &'static str)]) {
    on_page_thread(move || {
        for (src, want) in cases {
            let mut it = page("<p id=p>x</p>");
            let got = match it.run(&format!("var r; {src}")) {
                Ok(_) => {
                    let g = Value::Obj(it.global.clone());
                    it.enter(|it| it.get_named(&g, "r").and_then(|v| it.to_str(&v))).map_or("?".into(), |s| s.to_string())
                }
                Err(e) => format!("error: {e}"),
            };
            assert_eq!(got, *want, "{src}");
        }
    });
}

#[test]
fn language() {
    all(&[
        ("r = 1 + 2 * 3 ** 2 - 10 % 4", "17"),
        ("r = '5' * '2' + '1'", "101"),
        ("r = [1 == '1', 1 === '1', null == undefined, null === undefined, NaN == NaN, 0 == ''].join()", "true,false,true,false,false,true"),
        ("r = [5 & 3, 5 | 3, 5 ^ 3, ~5, 1 << 31, -1 >>> 0, -8 >> 1].join()", "1,7,6,-6,-2147483648,4294967295,-4"),
        ("r = [typeof 1, typeof '', typeof null, typeof undefined, typeof {}, typeof (() => 1), typeof nope, typeof true].join()", "number,string,object,undefined,object,function,undefined,boolean"),
        ("let a = 1; { let a = 2; { a++; } } r = a", "1"),
        ("function f(a, b = a + 1, ...c) { return a + b + c.length } r = f(1) + ',' + f(1, 5, 6, 7)", "3,8"),
        ("function f() { return arguments.length + [].slice.call(arguments, 1).join('') } r = f(1, 2, 3)", "323"),
        ("const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i); r = fs.map(f => f()).join()", "0,1,2"),
        ("var fs = []; for (var i = 0; i < 3; i++) fs.push(() => i); r = fs.map(f => f()).join()", "3,3,3"),
        ("let { a, b: { c = 5 } = {}, ...rest } = { a: 1, x: 2, y: 3 }; r = a + c + rest.x + rest.y", "11"),
        ("let [a, , b = 9, ...c] = [1, 2, undefined, 4, 5]; [a, b] = [b, a]; r = [a, b, c].join()", "9,1,4,5"),
        ("r = ((a, { b }) => a + b)(1, { b: 2 })", "3"),
        ("const o = { a: 1, ['b' + 1]: 2, f() { return this.a }, ...{ z: 3 } }; r = o.f() + o.b1 + o.z", "6"),
        ("const a = null; r = [a?.b, a?.b.c.d, a?.[0], ({ f: () => 7 }).f?.(), ({}).g?.()].join()", ",,,7,"),
        ("let a = null; a ??= 4; a ||= 5; a &&= 6; r = a", "6"),
        ("r = `a${1 + 1}b${`c${3}`}`", "a2bc3"),
        ("let s = 0; for (const x of [1, 2, 3, 4]) { if (x === 2) continue; if (x === 4) break; s += x } r = s", "4"),
        ("let s = ''; for (const k in { b: 1, a: 2, 3: 0, 1: 0 }) s += k; r = s", "13ba"),
        ("let n = 0; do { n++ } while (n < 5); while (n > 2) n--; r = n", "2"),
        ("function f(x) { switch (x) { case 1: return 'one'; case 2: case 3: return 'few'; default: return 'many' } } r = [f(1), f(2), f(3), f(9)].join()", "one,few,few,many"),
        ("function f() { try { throw new Error('x') } catch (e) { return e.message } finally { r = 'f' } } const q = f(); r = q + r", "xf"),
        ("try { null.x } catch (e) { r = (e instanceof TypeError) + e.name + ': ' + e.message }", "trueTypeError: Cannot read properties of null (reading 'x')"),
        ("try { nope() } catch ({ name, message }) { r = name + message }", "ReferenceErrornope is not defined"),
        ("try { const c = 1; c = 2 } catch (e) { r = e.message }", "c cannot be changed here"),
        ("try { x; let x = 1 } catch (e) { r = e.message }", "x is used before its line has run"),
        ("function A(x) { this.x = x } A.prototype.get = function () { return this.x }; const a = new A(4); r = [a.get(), a instanceof A, a.constructor === A].join()", "4,true,true"),
        ("r = (function f(n) { return n < 2 ? 1 : n * f(n - 1) })(10)", "3628800"),
        ("r = add(1, 2); function add(a, b) { return a + b }", "3"),
        ("const c = (() => { let n = 0; return { up: () => ++n } })(); c.up(); r = c.up()", "2"),
        ("let i = 5; r = [i++, i, --i, -i, +'3'].join()", "5,6,5,-5,3"),
        ("const o = { a: 1, b: 2 }; delete o.a; r = ['a' in o, 'b' in o, Object.keys(o)].join()", "false,true,b"),
        ("let s = 'a'; const t = s; s += 'b'; s += s; r = t + s", "aabab"),
        ("r = [0.1 + 0.2, 1 / 3, 1e21, -0, 1 / 0].join()", "0.30000000000000004,0.3333333333333333,1e+21,0,Infinity"),
        ("var o = { valueOf() { return 4 }, toString() { return 's' } }; r = [o + 1, `${o}`, o * 2].join()", "5,s,8"),
        ("r = (1, 2, 3)", "3"),
        ("r = b; var b = 2", "undefined"),
        ("r = p.textContent", "x"),
    ]);
    on_page_thread(|| {
        for src in ["class A {}", "async () => 1", "function* g() {}", "r = `", "if (", "let a; let a"] {
            let e = page("").run(src).unwrap_err();
            assert!(e.contains("line 1 of the script"), "{src}: {e}");
        }
    });
}

#[test]
fn arrays_and_objects() {
    all(&[
        ("r = [3, 1, 2].sort().join() + [10, 9, 1].sort().join() + [10, 9, 1].sort((a, b) => a - b).join()", "1,2,31,10,91,9,10"),
        ("const a = [{ k: 1, v: 'a' }, { k: 0, v: 'b' }, { k: 1, v: 'c' }, { k: 0, v: 'd' }]; r = a.sort((x, y) => x.k - y.k).map(x => x.v).join('')", "bdac"),
        ("const a = [1, 2, 3, 4, 5]; const b = a.splice(1, 2, 'x'); r = a.join() + '|' + b.join()", "1,x,4,5|2,3"),
        ("const a = [1]; a.push(2, 3); a.unshift(0); a.pop(); a.shift(); r = a.join() + a.length", "1,22"),
        ("const a = []; a[3] = 1; a[0] = 5; r = a.length + JSON.stringify(a); a.length = 1; r += a.length", "4[5,null,null,1]1"),
        ("r = [1, 2, 3].reduce((a, b) => a + b) + [[1], [2]].reduceRight((a, b) => a.concat(b)).join()", "62,1"),
        ("r = [[1, [2, [3]]].flat().length, [1, [2, [3]]].flat(Infinity).length, [1, 2].flatMap(x => [x, x]).length].join()", "3,3,4"),
        ("const a = [1, 2, 3]; r = [a.find(x => x > 1), a.findIndex(x => x > 5), a.some(x => x > 2), a.every(x => x > 2), a.includes(NaN), [NaN].includes(NaN), a.indexOf(3), a.at(-1), a.lastIndexOf(1)].join()", "2,-1,true,false,false,true,2,3,0"),
        ("r = [Array.from({ length: 3 }, (_, i) => i * 2), Array.from('ab'), Array.of(7), new Array(3).fill(0), Array(2).length].join('|')", "0,2,4|a,b|7|0,0,0|2"),
        ("r = Array.isArray([]) + '' + Array.isArray({}) + [1, 2, 3].slice(-2).join() + [1, 2].reverse().join()", "truefalse2,32,1"),
        ("r = [...[1, 2].entries()].map(([i, v]) => i + ':' + v).join() + [...'ab'].join()", "0:1,1:2a,b"),
        ("r = Object.entries({ a: 1, b: 2 }).map(([k, v]) => k + v).join() + Object.values({ x: 5 }) + JSON.stringify(Object.assign({}, { a: 1 }, { b: 2 })) + JSON.stringify(Object.fromEntries([['q', 1]]))", "a1,b25{\"a\":1,\"b\":2}{\"q\":1}"),
        ("const o = Object.freeze({ a: 1 }); o.a = 2; o.b = 3; delete o.a; r = JSON.stringify(o) + Object.isFrozen(o)", "{\"a\":1}true"),
        ("const q = { hi() { return 'hi ' + this.n } }; const o = Object.create(q); o.n = 'b'; r = o.hi() + o.hasOwnProperty('hi') + Object.prototype.hasOwnProperty.call(o, 'n')", "hi bfalsetrue"),
        ("r = Object.prototype.toString.call([]) + String({}) + String([1, [2, 3]])", "[object Array][object Object]1,2,3"),
        ("const s = new Set([1, 2, 2, 3]); s.delete(1); s.add(9); r = s.size + [...s].join() + s.has(2) + s.has(1)", "32,3,9truefalse"),
        ("const m = new Map([['a', 1]]); m.set('b', 2).set('a', 3); let t = ''; m.forEach((v, k) => t += k + v); r = t + m.get('a') + m.size + [...m.keys()] + m.get('z')", "a3b232a,bundefined"),
        ("const u = new Uint8Array(3); u[0] = 257; u[1] = -1; u[9] = 1; r = u.join() + u.length + Uint8Array.from([1, 2]).map(x => x * 200).join()", "1,255,03200,144"),
        ("const f = new Float64Array([1.5, 2]); r = f.reduce((a, b) => a + b, 0)", "3.5"),
        ("const o = {}; for (let i = 0; i < 40; i++) o['k' + i] = i; delete o.k3; r = [o.k39, o.k3, Object.keys(o).length].join()", "39,,39"),
        ("r = [].reduce((a, b) => a)", "error: TypeError: Reduce of empty array with no initial value"),
        ("new Array(-1)", "error: RangeError: Invalid array length"),
        ("const [a] = 5", "error: TypeError: value is not iterable"),
    ]);
}

#[test]
fn text_numbers_and_dates() {
    all(&[
        ("r = ['abc'.slice(-2), 'abc'.substring(2, 0), 'abc'.charAt(1), 'abc'[2], 'abc'.at(-1), 'abc'.charCodeAt(0), 'abc'.length].join()", "bc,ab,b,c,c,97,3"),
        ("r = ['é✓'.length, '😀'.length, 'a😀b'.slice(3), 'xéy'.indexOf('y'), [...'😀'].length, '✓'.codePointAt(0)].join()", "2,2,b,2,1,10003"),
        ("r = 'a-b-c'.replace('-', '+') + 'a-b-c'.replaceAll('-', '+') + 'a1b22'.replace(/\\d+/g, m => `<${m}>`) + 'John Smith'.replace(/(\\w+) (\\w+)/, '$2 $1 $$ $&')", "a+b-ca+b+ca<1>b<22>Smith John $ John Smith"),
        ("r = 'a,b,,c'.split(',').length + 'a1b2'.split(/\\d/).join('|') + 'abc'.split('').join('.') + 'a b'.split(' ', 1)", "4a|b|a.b.ca"),
        ("const m = 'x=12'.match(/(\\w)=(\\d+)/); r = [m[0], m[1], m[2], m.index, 'abab'.match(/a/g).length, 'q'.match(/z/), 'abc'.search(/c/)].join()", "x=12,x,12,0,2,,2"),
        ("const re = /a(?<n>\\d)/g; let t = '', m; while ((m = re.exec('a1a2')) !== null) t += m.groups.n + m.index; r = t + re.lastIndex + [...'a1a2'.matchAll(re)].length", "102202"),
        ("r = /^a+$/i.test('AAa') + '' + new RegExp('b+').test('abb') + String(/x\\/y/g)", "truetrue/x\\/y/g"),
        ("r = [' a '.trim() + '|', 'a'.padStart(3, '01'), 'a'.padEnd(3) + '|', 'ab'.repeat(2), 'Ab'.toUpperCase(), 'Ab'.toLowerCase(), 'abc'.startsWith('b', 1), 'abc'.endsWith('c'), 'abc'.includes('z'), 'b'.localeCompare('a')].join()", "a|,01a,a  |,abab,AB,ab,true,true,false,1"),
        ("r = [(1.005).toFixed(2), (2.5).toFixed(0), (0.5).toFixed(0), (9.995).toFixed(1), (1.25).toFixed(1), (-1.5).toFixed(0), (-0.001).toFixed(2), (1e21).toFixed(2), (0).toFixed(2), (99.5).toFixed(0)].join()", "1.00,3,1,10.0,1.3,-2,-0.00,1e+21,0.00,100"),
        ("r = [(255).toString(16), (5).toString(2), (0.5).toString(2), (123.456).toPrecision(4), (0.00001).toPrecision(2), (1234567.891).toLocaleString(), (5).toLocaleString('en', { minimumFractionDigits: 2 })].join(' ')", "ff 101 0.1 123.5 0.000010 1,234,567.891 5.00"),
        ("r = [parseInt('12px'), parseInt('ff', 16), parseInt('0x1f'), parseInt('z'), parseFloat('3.14abc'), parseFloat('.5'), parseFloat('1e3x'), parseFloat('-2.'), Number(''), Number('1a'), Number(null), Number([5])].join()", "12,255,31,NaN,3.14,0.5,1000,-2,0,NaN,0,5"),
        ("r = [Math.max(), Math.max(1, 3, 2), Math.min(1, NaN), Math.round(2.5), Math.round(-2.5), Math.sign(-3), Math.trunc(-1.5), Math.hypot(3, 4), Math.log2(8), Math.imul(0xffffffff, 5), Math.cbrt(27), Math.clz32(1)].join()", "-Infinity,3,NaN,3,-2,-1,-1,5,3,-5,3,31"),
        ("let ok = true; for (let i = 0; i < 100; i++) { const x = Math.random(); ok = ok && x >= 0 && x < 1 } r = ok && Math.random() !== Math.random()", "true"),
        ("r = [Number.isInteger(5), Number.isInteger(5.5), Number.isNaN('a'), isNaN('a'), isFinite(1), Number.MAX_SAFE_INTEGER].join()", "true,false,false,true,true,9007199254740991"),
        ("const d = new Date(2024, 1, 29, 5, 6, 7); r = [d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.toISOString()].join() + (new Date('2024-03-01') - new Date('2024-02-28')) / 864e5", "2024,1,29,4,5,2024-02-29T05:06:07.000Z2"),
        ("r = [Date.now() > 1.7e12, performance.now() > 0, String(new Date('x'))].join()", "true,true,Invalid Date"),
        ("r = encodeURIComponent('a b&é') + decodeURIComponent('%C3%A9')", "a%20b%26%C3%A9é"),
        ("decodeURIComponent('%zz')", "error: URIError: URI malformed"),
        ("(1).toFixed(101)", "error: RangeError: toFixed() digits argument must be between 0 and 100"),
        ("r = String.fromCharCode(72, 105) + String.fromCodePoint(128512)", "Hi😀"),
        ("const f = function (a) { return this.k + a }.bind({ k: 1 }, 5); r = f() + Math.max.apply(null, [1, 9])", "15"),
        ("try { new RegExp('(') } catch (e) { r = e.name }", "SyntaxError"),
    ]);
}

#[test]
fn json() {
    all(&[
        (r#"r = JSON.stringify({ a: [1, 'x"\n', null, undefined, () => 1], b: undefined, c: NaN, d: { e: true } })"#, r#"{"a":[1,"x\"\n",null,null,null],"c":null,"d":{"e":true}}"#),
        ("r = JSON.stringify({ a: [1, 2], b: {} }, null, 2)", "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {}\n}"),
        ("r = JSON.stringify({ a: 1, b: 2 }, ['b']) + JSON.stringify(undefined) + JSON.stringify({ toJSON() { return 5 } })", "{\"b\":2}undefined5"),
        (r#"const o = JSON.parse(' {"a": [1, -2.5e2, "\\u00e9\\ud83d\\ude00\\n"], "b": {"c": null}} '); r = o.a[1] + o.a[2] + o.b.c"#, "-250é😀\nnull"),
        ("JSON.parse('{a:1}')", "error: SyntaxError: Unexpected text in JSON at position 1"),
        ("JSON.parse('[1,')", "error: SyntaxError: Unexpected end of JSON input"),
        ("JSON.parse('1 2')", "error: SyntaxError: Unexpected text in JSON at position 2"),
        ("JSON.parse('['.repeat(5000))", "error: SyntaxError: JSON is nested too deeply"),
        ("const a = {}; a.a = a; JSON.stringify(a)", "error: TypeError: Converting circular structure to JSON"),
    ]);
}

#[test]
fn page_model() {
    all(&[
        ("const d = document.createElement('DIV'); d.className = 'a b'; d.id = 'q'; d.append('hi ', document.createElement('b')); document.body.append(d); r = d.outerHTML + (document.getElementById('q') === d)", "<div class=\"a b\" id=\"q\">hi <b></b></div>true"),
        ("p.innerHTML = '<i>1</i><i class=z>2</i>'; r = p.children.length + p.querySelector('.z').textContent + p.querySelectorAll('i').length + p.firstChild.nextSibling.className", "222z"),
        ("p.classList.add('a', 'b'); p.classList.toggle('a'); p.classList.toggle('c', true); p.classList.replace('b', 'd'); r = p.className + p.classList.contains('d') + p.classList.length", "d ctrue2"),
        ("p.style.backgroundColor = 'red'; p.style.setProperty('--x', '1'); p.style.width = 5 + 'px'; p.style.width = ''; r = p.getAttribute('style') + p.style.backgroundColor", "background-color: red; --x: 1;red"),
        ("p.dataset.fooBar = 1; r = p.getAttribute('data-foo-bar') + JSON.stringify(Object.keys(p.dataset)) + p.dataset.nope; delete p.dataset.fooBar; r += p.hasAttribute('data-foo-bar')", "1[\"fooBar\"]undefinedfalse"),
        ("p.hidden = true; p.setAttribute('aria-label', 'x'); r = p.outerHTML + p.hidden; p.hidden = false; p.toggleAttribute('open'); p.removeAttribute('aria-label'); r += p.outerHTML", "<p id=\"p\" hidden=\"\" aria-label=\"x\">x</p>true<p id=\"p\" open=\"\">x</p>"),
        ("const a = document.createElement('i'), b = a.cloneNode(); p.prepend(a); p.insertBefore(b, a); p.insertAdjacentHTML('beforeend', '<u>e</u>'); a.replaceWith('T'); b.remove(); r = p.innerHTML", "Tx<u>e</u>"),
        ("const f = document.createDocumentFragment(); f.append(document.createElement('a'), document.createElement('b')); p.replaceChildren(f); r = p.innerHTML + f.childNodes.length", "<a></a><b></b>0"),
        ("r = p.parentNode === document.body && p.closest('body') === document.body && p.matches('p#p') && document.contains(p) && !p.contains(document.body)", "true"),
        ("p.append(p)", "error: TypeError: an element cannot be put inside itself"),
        ("document.createElement('a b')", "error: TypeError: 'a b' is not a valid element name"),
        ("document.querySelector('p[')", "error: SyntaxError: 'p[' is not a selector I know"),
        ("p.innerHTML = '<select><option>a<option selected>b</select><input type=checkbox checked><input type=range min=1 max=5 value=9><textarea>t</textarea>'; const [s, c, g, t] = p.children; r = [s.value, s.selectedIndex, c.checked, g.value, t.value]; s.value = 'a'; c.checked = false; g.value = 2.4; t.value = 'n'; r = r.concat([s.value, c.checked, g.value, t.value]).join()", "b,1,true,5,t,a,false,2,n"),
        ("p.innerHTML = '<table><tr><td>1<td>2<tr><td>3</table>'; r = p.querySelectorAll('tr').length + p.querySelector('tr:nth-child(2) td').textContent", "23"),
        ("p.custom = 5; r = document.getElementById('p').custom + String(p.nope)", "5undefined"),
        ("const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); s.setAttribute('viewBox', '0 0 1 1'); r = s.getAttribute('viewBox') + s.outerHTML", "0 0 1 1<svg viewbox=\"0 0 1 1\"></svg>"),
        ("r = matchMedia('(max-width: 900px)').matches + '' + matchMedia('(min-width: 900px)').matches + matchMedia('(prefers-color-scheme: dark)').matches + p.getBoundingClientRect().width", "falsetruefalse0"),
    ]);
}

#[test]
fn events() {
    all(&[
        ("let t = ''; const b = document.createElement('button'); p.append(b); b.addEventListener('click', e => t += 'b' + (e.target === b)); p.addEventListener('click', function (e) { t += 'p' + (this === p) + (e.currentTarget === p) }); document.addEventListener('click', () => t += 'd'); window.addEventListener('click', () => t += 'w'); b.click(); r = t", "btrueptruetruedw"),
        ("let t = ''; p.onclick = e => { t += 1; e.stopPropagation() }; document.body.onclick = () => t += 2; p.click(); p.onclick = null; p.click(); r = t", "12"),
        ("let n = 0; const f = () => n++; p.addEventListener('x', f); p.addEventListener('x', f); p.addEventListener('x', () => n += 10, { once: true }); p.dispatchEvent(new Event('x')); p.dispatchEvent(new Event('x')); p.removeEventListener('x', f); p.dispatchEvent(new Event('x')); r = n", "12"),
        ("p.innerHTML = '<button onclick=\"this.textContent = event.type + n\">a</button>'; var n = 3; p.firstChild.click(); r = p.textContent", "click3"),
        ("p.innerHTML = '<label>A<input type=checkbox></label>'; let t = []; p.addEventListener('change', e => t.push(e.target.checked)); p.firstChild.click(); p.firstChild.click(); r = t.join()", "true,false"),
        ("p.innerHTML = '<input type=checkbox>'; p.firstChild.addEventListener('click', e => e.preventDefault()); p.firstChild.click(); r = p.firstChild.checked", "false"),
        ("p.innerHTML = '<input type=radio name=a id=x><input type=radio name=a id=y>'; x.click(); y.click(); r = x.checked + '' + y.checked", "falsetrue"),
        ("p.innerHTML = '<details><summary>s</summary>t</details>'; const d = p.firstChild; let n = 0; d.addEventListener('toggle', () => n++); d.firstChild.click(); r = d.open + '' + n", "true1"),
        ("p.innerHTML = '<button disabled>'; let n = 0; p.firstChild.onclick = () => n++; p.firstChild.click(); r = n", "0"),
        ("p.innerHTML = '<form><button>go</button></form>'; let n = 0; p.firstChild.onsubmit = e => { n++; e.preventDefault() }; p.querySelector('button').click(); r = n", "1"),
        ("p.innerHTML = '<input id=i>'; let t = ''; i.onfocus = () => t += 'f'; i.onblur = () => t += 'b'; i.focus(); r = document.activeElement === i; i.blur(); r += t", "truefb"),
    ]);
}

#[test]
fn an_error_in_one_listener_leaves_the_others_running() {
    on_page_thread(|| {
        let mut it = page("<p id=p>x</p>");
        it.run("p.onclick = () => nope.x; p.addEventListener('click', () => p.textContent = 'ok'); p.click()").unwrap();
        assert_eq!(it.web.notices, ["script error: ReferenceError: nope is not defined"]);
        let p = it.dom.by_id("p").unwrap();
        assert_eq!(it.dom.text_content(p), "ok");
    });
}

#[test]
fn timers_run_in_order_and_can_be_cancelled() {
    on_page_thread(|| {
        let mut it = page("<p id=p></p>");
        it.run("let n = 0; setTimeout((a) => p.append('b' + a), 20, 7); setTimeout(() => p.append('a')); const c = setTimeout(() => p.append('no'), 5); clearTimeout(c); const i = setInterval(() => { p.append('i'); if (++n == 2) clearInterval(i) }, 1); requestAnimationFrame(t => p.append(typeof t))").unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !it.web.timers.is_empty() && Instant::now() < end {
            assert!(it.enter(|it| it.run_timers()).is_ok());
            std::thread::sleep(Duration::from_millis(5));
        }
        let p = it.dom.by_id("p").unwrap();
        let t = it.dom.text_content(p);
        assert!(t.starts_with("ab7"), "{t}");
        assert!(t.matches('i').count() == 2 && t.contains("number") && !t.contains("no"), "{t}");
        assert!(it.run("for (;;) setTimeout(() => 1, 1e6)").unwrap_err().contains("too many timers"));
        it.web.timers.clear();
        assert!(it.run("setTimeout('p.remove()')").unwrap_err().contains("not run as code"));
    });
}

#[test]
fn storage_and_hash() {
    on_page_thread(|| {
        let mut it = page("<p id=p></p><a id=a href='#p'>x</a>");
        it.run("localStorage.setItem('k', 5); localStorage.x = 'y'; localStorage.removeItem('x'); p.textContent = localStorage.getItem('k') + localStorage.getItem('no') + localStorage.length").unwrap();
        let p = it.dom.by_id("p").unwrap();
        assert_eq!(it.dom.text_content(p), "5null1");
        assert!(it.web.storage_changed);
        assert!(it.run("localStorage.big = 'x'.repeat(1100000)").unwrap_err().contains("storage is full"));
        it.run("a.click()").unwrap();
        assert_eq!(it.web.hash, "#p");
        assert!(it.web.hash_changed && it.web.scroll.is_some());
        it.run("location.hash = 'q'; if (location.hash !== '#q') throw 1; history.replaceState(null, '', '#z')").unwrap();
        assert_eq!(it.web.hash, "#z");
        it.run("location.href = 'https://example.com'").unwrap();
        assert!(it.web.notices[0].contains("does not do"));
    });
}

// ---------- limits ----------

/// Runs a runaway script, checks what stopped it, and that the page still works after.
fn stopped(cases: &'static [(&'static str, &'static str)]) {
    on_page_thread(move || {
        for (src, why) in cases {
            let mut it = page("<p id=p>x</p>");
            let start = Instant::now();
            let e = it.run(src).expect_err(src);
            assert!(e.contains(why), "{src}: {e}");
            assert!(start.elapsed() < Duration::from_secs(5), "{src} took {:?}", start.elapsed());
            // what it still holds may fill the page's memory; everything else has to work again
            match it.run("document.body.innerHTML = '<b id=q>still here</b>'") {
                Ok(()) => assert!(it.dom.by_id("q").is_some()),
                Err(e) => assert!(e.contains("too much memory"), "{src}: after: {e}"),
            }
        }
    });
}

#[test]
fn endless_loops_are_stopped() {
    stopped(&[
        ("while (true) {}", "ran for too long"),
        ("for (;;) { try { while (true) {} } catch (e) {} finally {} }", "ran for too long"),
        ("const a = [1]; for (;;) a.map(x => x)", "ran for too long"),
        ("const b = document.body; for (;;) b.querySelectorAll('p')", "ran for too long"),
        ("/^(a+)+$/.test('a'.repeat(40) + 'b')", "pattern took too long"),
    ]);
}

#[test]
fn endless_recursion_is_stopped() {
    stopped(&[
        ("function f() { return f() + 1 } f()", "called itself too many times"),
        ("function f() { try { f() } catch (e) { f() } } f()", "called itself too many times"),
        ("const o = { toString() { return '' + this } }; '' + o", "called itself too many times"),
        ("const a = []; a[0] = a; String(a)", "called itself too many times"),
        ("p.onclick = () => p.click(); p.click()", "called itself too many times"),
        ("const f = n => [1].map(() => f(n + 1)); f(0)", "called itself too many times"),
    ]);
}

#[test]
fn huge_texts_and_lists_are_stopped() {
    stopped(&[
        ("let s = 'x'; for (;;) s += s", "text that is too long"),
        ("'x'.repeat(1e9)", "text that is too long"),
        ("'x'.padStart(1e9)", "text that is too long"),
        ("let s = 'abcd'.repeat(1000); for (;;) s = s.replace(/b/g, '$&$&$&')", ""),
        ("let s = 'x'.repeat(1e5); const a = new Array(1000).fill(s); a.join('')", "text that is too long"),
        ("new Array(1e9)", "too much memory"),
        ("new Float64Array(1e9)", "too much memory"),
        ("const a = []; a[900000000] = 1", "too much memory"),
        ("let a = [1]; for (;;) a = a.concat(a)", "too much memory"),
        ("let a = [1]; for (;;) a.push(...a)", "too much memory"),
        ("const a = []; for (;;) a.push('x'.repeat(1e5) + a.length)", "too much memory"),
        ("Array.from({ length: 1e9 })", "too much memory"),
        ("const a = []; for (;;) a.push({})", ""),
        ("const s = new Set(); for (let i = 0; ; i++) s.add('key' + i)", ""),
        ("for (;;) document.body.append(document.createElement('p'))", ""),
        ("for (;;) document.body.innerHTML += '<p>more</p>'", ""),
        ("let o = {}; for (;;) o = { o }", ""),
    ]);
}

#[test]
fn memory_never_goes_far_past_the_limit() {
    on_page_thread(|| {
        // no time limit here, so that memory is what stops it
        let limits = Limits { steps: u64::MAX, time: Duration::from_secs(60), ..Default::default() };
        for src in ["const a = []; for (;;) a.push({ x: a.length })", "const a = []; for (;;) a.push('some text ' + a.length)", "for (;;) document.body.append(document.createElement('p'))"] {
            let mut it = Interp::new("", Web::default(), limits, Arc::default());
            let base = super::live_bytes();
            it.enter(|it| {
                let r = it.run_source(src);
                let e = r.err().map(|e| it.describe(e)).unwrap_or_default();
                assert!(e.contains("too much memory"), "{src}: {e}");
                assert!(super::live_bytes() - base < 9 << 20);
            });
        }
    });
}

#[test]
fn a_closed_page_stops_its_script() {
    on_page_thread(|| {
        let flag = Arc::new(AtomicBool::new(false));
        let mut it = Interp::new("", Web::default(), Limits { time: Duration::from_secs(60), steps: u64::MAX, ..Default::default() }, flag.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let start = Instant::now();
        assert!(it.run("while (true) {}").unwrap_err().contains("closed"));
        assert!(start.elapsed() < Duration::from_secs(5));
    });
}

#[test]
fn unreachable_values_and_elements_are_freed() {
    on_page_thread(|| {
        let mut it = page("<p id=p>x</p>");
        it.run("var keep = { me: null }; keep.me = keep; p.mark = 'm'").unwrap();
        it.sweep();
        let (objs, nodes) = (it.live_objects(), it.dom.nodes.len());
        for _ in 0..40 {
            // loops between objects, functions and elements, all thrown away
            it.run("(() => { for (let i = 0; i < 200; i++) { const a = {}, b = { a }; a.b = b; a.f = () => b; const e = document.createElement('i'); e.onclick = () => e; e.x = a; } })()").unwrap();
        }
        it.sweep();
        assert!(it.live_objects() <= objs + 5, "{} objects before, {} after", objs, it.live_objects());
        assert!(it.dom.nodes.len() < nodes + 2000, "{} slots", it.dom.nodes.len());
        it.run("if (keep.me !== keep || p.mark !== 'm') throw 'lost'").unwrap();
        // a long chain must not use up the stack when it goes
        it.run("var o = null; for (let i = 0; i < 15000; i++) o = { o }; o = null").unwrap();
    });
}

#[test]
fn closing_a_page_gives_its_memory_back() {
    on_page_thread(|| {
        let once = || {
            let mut it = page("<p id=p>x</p>");
            it.run("var a = []; for (let i = 0; i < 3000; i++) { const o = { i, f: () => o }; a.push(o) } p.o = a").unwrap();
        };
        once();
        let before = super::live_bytes();
        once();
        assert!(super::live_bytes() - before < 20_000, "{} bytes left", super::live_bytes() - before);
    });
}

// ---------- safety ----------

#[test]
fn scripts_cannot_reach_files_network_or_programs() {
    on_page_thread(|| {
        let mut it = page("");
        for name in [
            "fetch", "XMLHttpRequest", "WebSocket", "EventSource", "Worker", "SharedWorker", "importScripts", "require", "process", "Deno", "Bun",
            "ActiveXObject", "FileReader", "File", "Blob", "open", "showOpenFilePicker", "showSaveFilePicker", "indexedDB", "eval", "Image", "Audio",
            "RTCPeerConnection", "Notification", "chrome", "external", "WebAssembly",
        ] {
            assert!(!it.has_global(name), "{name}");
            let e = it.run(&format!("{name}('x')")).unwrap_err();
            assert!(e.contains("not defined"), "{name}: {e}");
        }
        for src in ["Function('return 1')()", "new Function('return 1')", "(() => 1).constructor('return 1')()", "[].map.constructor('x')"] {
            assert!(it.run(src).unwrap_err().contains("not supported"), "{src}");
        }
        assert!(it.run("navigator.sendBeacon('http://x')").unwrap_err().contains("not a function"));
        assert!(it.run("import('x')").is_err());
        assert!(it.run("import x from 'x'").is_err());
    });
}
