# HTML Engine Spike Raw

Raw output behind [HTML Engine Spike](../HTML%20Engine%20Spike.md). Spike code: `D:\Dev\scratch\js-spike` (src/main.rs Boa, src/qjs.rs QuickJS, src/prelude.js stubs, node-bench.js V8)

## Final run, real ids and slider values, ms (load / all handlers fired once)

```
lecture                     V8 load  V8 fire   QJS load  QJS fire   Boa load  Boa fire  handlers
01 ML introduction              1.2      0.3       1.6       0.0        4.2       0.1
02 supervised setup             2.4      3.5       3.4       5.7        8.4      15.0
03 decision trees              31.2    239.1      60.6     618.4      301.4    2153.6
04 random forests               3.3     10.1       4.9      18.0       12.3      50.6
05 boosting part 1              1.0     47.9       1.3     150.6        5.7     459.2
06 bias variance quiz           1.9      5.1       2.6       8.2        5.2      23.4
07 svm part 2 interactive      79.3   1111.3     193.7    7277.0     1011.4   34266.4      91
08 lecture bias variance       32.1     60.7     143.6     303.3      612.0    1125.9      77
09 linear regression            1.4      5.3       1.8      12.7        4.0      35.4
```

Peak RAM: QuickJS 12.6 MB (08), 11.0 MB (03). Boa 21.1 MB (08), 18.3 MB (03)
Exe size: qjs-spike.exe 1.1 MB, js-spike.exe (Boa) 12 MB

First run (before real slider values) had 07 at C = 10^5, SMO barely converged: Boa 24 s+, QuickJS 14.6 s, V8 0.33 s. Not representative

## Boa run log (errors and API groups per lecture)

```
## 01_ML_introduction.html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 25318
SCRIPT 0 ERROR: TypeError: cannot convert 'null' or 'undefined' to object
    at <anonymous> (unknown at :89:49)
    at forEach (native)
    at <main> (unknown at :89:43)
[dataset] dataset.topic
[document] document.querySelectorAll  document.querySelectorAll()
[el] el.dataset  el.innerHTML=  el.value=
event types: 
handler errors (0 distinct):

timing: top level scripts 4.2 ms, firing every handler 0.1 ms

## 02-supervised-setup.html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 26468
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[dataset] dataset.oi  dataset.w  dataset.w=
[document] document.createElement  document.createElement()  document.documentElement  document.fonts  document.fonts.ready  document.fonts.ready.then()  document.getElementById  document.getElementById()  document.querySelector  document.querySelector()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:click  el.addEventListener:keydown  el.appendChild  el.appendChild()  el.classList  el.className=  el.dataset  el.getAttribute  el.getAttribute:aria-pressed  el.getAttribute:href  el.getBoundingClientRect  el.getBoundingClientRect()  el.hasAttribute  el.hasAttribute()  el.hidden  el.hidden=  el.href=  el.id=  el.innerHTML=  el.querySelector  el.querySelector()  el.querySelectorAll  el.querySelectorAll()  el.setAttribute  el.setAttribute:aria-pressed  el.style  el.textContent=  el.value  el.value=
[event] event.key  event.target
[mutationobserver] mutationobserver.observe  mutationobserver.observe()
[new MutationObserver] new MutationObserver
[rect] rect.top
[style] style.width=
[window] window.addEventListener  window.addEventListener:resize  window.addEventListener:scroll  window.matchMedia  window.setTimeout
event types: click x81, keydown x3, scroll x1, resize x1
handler errors (0 distinct):

timing: top level scripts 8.4 ms, firing every handler 15.0 ms

## 03-decision-trees.html
inline scripts 1, external scripts 2, inline on* handlers 0, js bytes 23884
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[ctx] ctx.arc  ctx.arc()  ctx.beginPath  ctx.beginPath()  ctx.clearRect  ctx.clearRect()  ctx.fill  ctx.fill()  ctx.fillRect  ctx.fillRect()  ctx.fillStyle=  ctx.fillText  ctx.fillText()  ctx.font=  ctx.lineTo  ctx.lineTo()  ctx.lineWidth=  ctx.moveTo  ctx.moveTo()  ctx.restore  ctx.restore()  ctx.rotate  ctx.rotate()  ctx.save  ctx.save()  ctx.setTransform  ctx.setTransform()  ctx.stroke  ctx.stroke()  ctx.strokeRect  ctx.strokeRect()  ctx.strokeStyle=  ctx.textAlign=  ctx.translate  ctx.translate()
[dataset] dataset.f  dataset.i  dataset.m
[document] document.createElement  document.createElement()  document.createElementNS  document.createElementNS()  document.getElementById  document.getElementById()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:change  el.addEventListener:click  el.addEventListener:input  el.appendChild  el.appendChild()  el.checked  el.classList  el.className=  el.createSVGPoint  el.createSVGPoint()  el.createSVGPoint().matrixTransform  el.createSVGPoint().matrixTransform()  el.createSVGPoint().matrixTransform().x  el.createSVGPoint().x=  el.createSVGPoint().y=  el.dataset  el.disabled=  el.getAttribute  el.getAttribute:href  el.getBoundingClientRect  el.getBoundingClientRect()  el.getContext  el.getContext()  el.getScreenCTM  el.getScreenCTM()  el.getScreenCTM().inverse  el.getScreenCTM().inverse()  el.height=  el.innerHTML=  el.onchange=  el.onclick=  el.oninput=  el.querySelector  el.querySelector()  el.querySelectorAll  el.querySelectorAll()  el.setAttribute  el.setAttribute:class  el.setAttribute:cx  el.setAttribute:cy  el.setAttribute:d  el.setAttribute:fill  el.setAttribute:font-size  el.setAttribute:font-weight  el.setAttribute:height  el.setAttribute:opacity  el.setAttribute:points  el.setAttribute:r  el.setAttribute:rx  el.setAttribute:stroke  el.setAttribute:stroke-dasharray  el.setAttribute:stroke-width  el.setAttribute:style  el.setAttribute:text-anchor  el.setAttribute:transform  el.setAttribute:width  el.setAttribute:x  el.setAttribute:x1  el.setAttribute:x2  el.setAttribute:y  el.setAttribute:y1  el.setAttribute:y2  el.style  el.textContent=  el.value  el.value=  el.width=
[event] event.clientX  event.clientY
[intersectionobserver] intersectionobserver.observe  intersectionobserver.observe()
[new IntersectionObserver] new IntersectionObserver
[rect] rect.width
[style] style.cursor=  style.display=  style.height=  style.width=
[window] window.addEventListener  window.addEventListener:load  window.addEventListener:resize
event types: click x35, change x5, input x4, resize x1, load x1
handler errors (0 distinct):

timing: top level scripts 301.4 ms, firing every handler 2153.6 ms

## 04-Random-forests.html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 15347
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[document] document.createElement  document.createElement()  document.createTextNode  document.createTextNode()  document.documentElement  document.getElementById  document.getElementById()  document.querySelector  document.querySelector()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:click  el.addEventListener:input  el.appendChild  el.appendChild()  el.classList  el.className=  el.clientHeight  el.disabled=  el.getAttribute  el.getAttribute:href  el.getBoundingClientRect  el.getBoundingClientRect()  el.innerHTML=  el.lastChild  el.querySelector  el.querySelector()  el.scrollHeight  el.scrollTop  el.setAttribute  el.setAttribute:aria-expanded  el.style  el.textContent=  el.type=  el.value  el.value=
[rect] rect.top
[style] style.background=  style.width=
[window] window.addEventListener  window.addEventListener:scroll
event types: scroll x1, click x955, input x1
handler errors (0 distinct):

timing: top level scripts 12.3 ms, firing every handler 50.6 ms

## 05-boosting_part1.html
inline scripts 1, external scripts 2, inline on* handlers 0, js bytes 18743
[classList] classList.add  classList.add()  classList.toggle  classList.toggle()
[ctx] ctx.arc  ctx.arc()  ctx.beginPath  ctx.beginPath()  ctx.clearRect  ctx.clearRect()  ctx.clip  ctx.clip()  ctx.fill  ctx.fill()  ctx.fillRect  ctx.fillRect()  ctx.fillStyle=  ctx.fillText  ctx.fillText()  ctx.font=  ctx.lineTo  ctx.lineTo()  ctx.lineWidth=  ctx.moveTo  ctx.moveTo()  ctx.rect  ctx.rect()  ctx.restore  ctx.restore()  ctx.rotate  ctx.rotate()  ctx.save  ctx.save()  ctx.setLineDash  ctx.setLineDash()  ctx.setTransform  ctx.setTransform()  ctx.stroke  ctx.stroke()  ctx.strokeStyle=  ctx.textAlign=  ctx.textBaseline=  ctx.translate  ctx.translate()
[dataset] dataset.h  dataset.o  dataset.q  dataset.s
[document] document.addEventListener  document.addEventListener:DOMContentLoaded  document.createElement  document.createElement()  document.getElementById  document.getElementById()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:click  el.appendChild  el.appendChild()  el.classList  el.className=  el.clientWidth  el.dataset  el.disabled=  el.getBoundingClientRect  el.getBoundingClientRect()  el.getContext  el.getContext()  el.height=  el.innerHTML=  el.onchange=  el.onclick=  el.oninput=  el.querySelectorAll  el.querySelectorAll()  el.style  el.textContent=  el.value  el.value=  el.width=
[event] event.clientX  event.clientY  event.target
[intersectionobserver] intersectionobserver.observe  intersectionobserver.observe()
[new IntersectionObserver] new IntersectionObserver
[rect] rect.left  rect.top
[style] style.height=
[window] window.addEventListener  window.addEventListener:resize  window.setTimeout
event types: click x14, input x2, change x1, resize x1, DOMContentLoaded x1
handler errors (4 distinct):
  x2 onclick (el): TypeError: cannot convert 'null' or 'undefined' to object
  x1 onchange (el): TypeError: cannot convert 'null' or 'undefined' to object
  x1 onDOMContentLoaded (document): TypeError: cannot convert 'null' or 'undefined' to object
  x1 timer/raf: TypeError: cannot convert 'null' or 'undefined' to object
timing: top level scripts 5.7 ms, firing every handler 459.2 ms

## 06-model-assessment-bias-variance-quiz (1).html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 26285
[classList] classList.add  classList.add()
[dataset] dataset.left  dataset.left=
[document] document.createElement  document.createElement()  document.getElementById  document.getElementById()
[el] el.addEventListener  el.addEventListener:click  el.appendChild  el.appendChild()  el.classList  el.className=  el.dataset  el.disabled=  el.href=  el.id=  el.innerHTML=  el.querySelector  el.querySelector()  el.style  el.textContent=  el.type=
[style] style.width=
[window] window.scrollTo
event types: click x129
handler errors (0 distinct):

timing: top level scripts 5.2 ms, firing every handler 23.4 ms

## 07-svm_part2_interactive.html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 55259
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[ctx] ctx.arc  ctx.arc()  ctx.beginPath  ctx.beginPath()  ctx.clearRect  ctx.clearRect()  ctx.clip  ctx.clip()  ctx.closePath  ctx.closePath()  ctx.createImageData  ctx.createImageData()  ctx.drawImage  ctx.drawImage()  ctx.ellipse  ctx.ellipse()  ctx.fill  ctx.fill()  ctx.fillRect  ctx.fillRect()  ctx.fillStyle=  ctx.fillText  ctx.fillText()  ctx.font=  ctx.globalAlpha=  ctx.imageSmoothingEnabled=  ctx.lineTo  ctx.lineTo()  ctx.lineWidth=  ctx.moveTo  ctx.moveTo()  ctx.putImageData  ctx.putImageData()  ctx.rect  ctx.rect()  ctx.restore  ctx.restore()  ctx.rotate  ctx.rotate()  ctx.save  ctx.save()  ctx.setLineDash  ctx.setLineDash()  ctx.setTransform  ctx.setTransform()  ctx.stroke  ctx.stroke()  ctx.strokeRect  ctx.strokeRect()  ctx.strokeStyle=  ctx.textAlign=  ctx.textBaseline=  ctx.translate  ctx.translate()
[dataset] dataset.c  dataset.i  dataset.j  dataset.l  dataset.n  dataset.p
[document] document.createElement  document.createElement()  document.getElementById  document.getElementById()  document.querySelector  document.querySelector()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:pointerdown  el.addEventListener:pointermove  el.addEventListener:pointerup  el.checked  el.checked=  el.classList  el.clientWidth  el.dataset  el.getAttribute  el.getAttribute:href  el.getBoundingClientRect  el.getBoundingClientRect()  el.getContext  el.getContext()  el.height=  el.innerHTML=  el.onchange=  el.onclick=  el.oninput=  el.querySelector  el.querySelector()  el.querySelectorAll  el.querySelectorAll()  el.setPointerCapture  el.setPointerCapture()  el.style  el.textContent=  el.value  el.value=  el.width=
[event] event.clientX  event.clientY  event.pointerId
[imagedata] imagedata.data
[intersectionobserver] intersectionobserver.observe  intersectionobserver.observe()
[new IntersectionObserver] new IntersectionObserver
[rect] rect.left  rect.top
[style] style.cursor=  style.display=  style.height=
[window] window.addEventListener  window.addEventListener:resize  window.requestAnimationFrame  window.setTimeout
event types: resize x1, pointerdown x9, pointermove x9, pointerup x9, change x6, click x37, input x21
handler errors (1 distinct):
  x9 onclick (el): TypeError: cannot convert 'null' or 'undefined' to object
timing: top level scripts 1011.4 ms, firing every handler 34266.4 ms

## 08-Lecture model-assessment-bias-variance.html
inline scripts 1, external scripts 0, inline on* handlers 1, js bytes 33453
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[ctx] ctx.arc  ctx.arc()  ctx.beginPath  ctx.beginPath()  ctx.clearRect  ctx.clearRect()  ctx.clip  ctx.clip()  ctx.closePath  ctx.closePath()  ctx.fill  ctx.fill()  ctx.fillRect  ctx.fillRect()  ctx.fillStyle=  ctx.fillText  ctx.fillText()  ctx.font=  ctx.lineTo  ctx.lineTo()  ctx.lineWidth=  ctx.moveTo  ctx.moveTo()  ctx.rect  ctx.rect()  ctx.restore  ctx.restore()  ctx.rotate  ctx.rotate()  ctx.save  ctx.save()  ctx.setLineDash  ctx.setLineDash()  ctx.setTransform  ctx.setTransform()  ctx.stroke  ctx.stroke()  ctx.strokeRect  ctx.strokeRect()  ctx.strokeStyle=  ctx.textAlign=  ctx.translate  ctx.translate()
[dataset] dataset.i  dataset.k
[document] document.createElement  document.createElement()  document.getElementById  document.getElementById()  document.querySelector  document.querySelector()  document.querySelectorAll  document.querySelectorAll()
[el] el.appendChild  el.appendChild()  el.classList  el.className=  el.clientHeight  el.clientWidth  el.dataset  el.getContext  el.getContext()  el.height  el.innerHTML=  el.onchange=  el.onclick=  el.oninput=  el.parentNode  el.querySelector  el.querySelector()  el.querySelectorAll  el.querySelectorAll()  el.textContent=  el.value  el.value=  el.width
[window] window.addEventListener  window.addEventListener:resize
event types: resize x1, click x65, input x8, change x4
handler errors (0 distinct):

timing: top level scripts 612.0 ms, firing every handler 1125.9 ms

## 09-Linear Regression Lesson.html
inline scripts 1, external scripts 0, inline on* handlers 0, js bytes 19166
[classList] classList.add  classList.add()  classList.remove  classList.remove()  classList.toggle  classList.toggle()
[dataset] dataset.i  dataset.id  dataset.lr  dataset.o  dataset.part  dataset.title
[document] document.documentElement  document.getElementById  document.getElementById()  document.querySelector  document.querySelector()  document.querySelectorAll  document.querySelectorAll()
[el] el.addEventListener  el.addEventListener:click  el.addEventListener:input  el.children  el.classList  el.className=  el.clientHeight  el.clientWidth  el.closest  el.closest()  el.dataset  el.disabled  el.disabled=  el.id  el.innerHTML=  el.querySelector  el.querySelector()  el.querySelectorAll  el.querySelectorAll()  el.style  el.textContent  el.textContent=  el.value  el.value=
[event] event.target
[mutationobserver] mutationobserver.observe  mutationobserver.observe()
[navigator] navigator.clipboard  navigator.clipboard.writeText  navigator.clipboard.writeText()
[new MutationObserver] new MutationObserver
[new ResizeObserver] new ResizeObserver
[resizeobserver] resizeobserver.observe  resizeobserver.observe()
[style] style.getPropertyValue  style.getPropertyValue()  style.getPropertyValue().trim  style.getPropertyValue().trim()  style.width=
[window] window.getComputedStyle
event types: input x8, click x15
handler errors (0 distinct):

timing: top level scripts 4.0 ms, firing every handler 35.4 ms

```

## QuickJS run log

```
## 01_ML_introduction.html
SCRIPT 0 ERROR: cannot read property 'forEach' of undefined     at <anonymous> (eval_script:92:3) /     at forEach (native) /     at <eval> (eval_script:89:44)
timing: top level scripts 1.6 ms, firing every handler 0.0 ms

## 02-supervised-setup.html
timing: top level scripts 3.4 ms, firing every handler 5.7 ms

## 03-decision-trees.html
timing: top level scripts 60.6 ms, firing every handler 618.4 ms

## 04-Random-forests.html
timing: top level scripts 4.9 ms, firing every handler 18.0 ms

## 05-boosting_part1.html
handler errors:
  onclick (el): TypeError: cannot read property 'l' of undefined
  onclick (el): TypeError: cannot read property '0' of undefined
  onchange (el): TypeError: cannot read property 'xr' of undefined
  onDOMContentLoaded (document): TypeError: cannot read property 'xr' of undefined
  timer/raf: TypeError: cannot read property 'xr' of undefined
timing: top level scripts 1.3 ms, firing every handler 150.6 ms

## 06-model-assessment-bias-variance-quiz (1).html
timing: top level scripts 2.6 ms, firing every handler 8.2 ms

## 07-svm_part2_interactive.html
handler errors:
  onclick (el): TypeError: cannot read property 'l' of undefined
timing: top level scripts 193.7 ms, firing every handler 7277.0 ms

## 08-Lecture model-assessment-bias-variance.html
timing: top level scripts 143.6 ms, firing every handler 303.3 ms

## 09-Linear Regression Lesson.html
timing: top level scripts 1.8 ms, firing every handler 12.7 ms

```

## CSS and layout spike (src/css.rs), 1000 px wide, ms

```
file                                              elems  rules boxes html ms  css ms  cascade   build  layout  relay1  resize   height
01_ML_introduction.html                             415    106   496    0.41    0.21     2.83    0.96    0.46   0.023    0.24     8028
02-supervised-setup.html                             20     93    26    0.06    0.18     0.07    0.05    0.04   0.009    0.01      428
03-decision-trees.html                              537    115   678    0.45    0.19     3.85    1.28    1.41   0.032    0.24    11255
04-Random-forests.html                              516    143   598    0.94    0.27     3.42    1.17    1.71   0.044    0.61    11499
05-boosting_part1.html                              266     64   312    0.36    0.10     1.42    0.70    0.22   0.015    0.11     5640
06-model-assessment-bias-variance-quiz (1).html      25     61    22    0.05    0.11     0.15    0.04    0.01   0.004    0.00      328
07-svm_part2_interactive.html                       472     76   643    0.46    0.15     2.71    1.25    0.81   0.029    0.28     8737
08-Lecture model-assessment-bias-variance.html      483     95   593    0.44    0.15     2.25    1.16    0.36   0.026    0.16    11268
09-Linear Regression Lesson.html                    244     94   299    0.26    0.14     1.41    0.64    0.22   0.014    0.10     6227
```

relay1 = relayout after marking one text leaf dirty, resize = relayout at 800 px. Peak RAM 14.2 MB (08) incl. Segoe UI regular and bold. css-spike.exe 1.09 MB
