// Keep generated shaders in memory. Serve one loopback page to a temporary
// browser profile, compiling and linking both stages for each case.
import {createServer} from 'node:http';
import {spawn} from 'node:child_process';
import {mkdtempSync, rmSync, mkdirSync} from 'node:fs';
import {resolve} from 'node:path';
import {text} from 'node:stream/consumers';
const cases = (await text(process.stdin)).split('\0').map(row => {
    const i = row.indexOf('\n');
    return [row.slice(0, i), row.slice(i+1)];
});
function validate(shaders) {
    const gl = document.createElement('canvas').getContext('webgl2');
    if (!gl) throw Error('WebGL2 context creation failed');
    const vs = '#version 300 es\nvoid main(){gl_Position=vec4(1.0);}';
    const ps = '#version 300 es\nprecision highp float;out vec4 c;void main(){c=vec4(1.0);}';
    for (const [name, src] of shaders) {
        const program = gl.createProgram();
        for (const [type, source] of [[gl.VERTEX_SHADER, name.endsWith('.vpo') ? src : vs],
                                     [gl.FRAGMENT_SHADER, name.endsWith('.fpo') ? src : ps]]) {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source);
            gl.compileShader(shader);
            if (!gl.getShaderParameter(shader,gl.COMPILE_STATUS)) throw Error(name+' '+gl.getShaderInfoLog(shader));
            gl.attachShader(program, shader);
            gl.deleteShader(shader);
        }
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program,gl.LINK_STATUS)) throw Error(name+' '+gl.getProgramInfoLog(program));
        gl.deleteProgram(program);
    }
    return 'PASS '+shaders.length+' '+gl.getParameter(gl.VERSION);
}
const html = '<!doctype html><body><script>try{document.body.textContent=('
    +validate+')('+JSON.stringify(cases).replaceAll('<','\\u003c')
    +')}catch(e){document.body.textContent=String(e)}</script></body>';
const server=createServer((req,res)=>{
    res.setHeader('Cache-Control','no-store');
    res.setHeader('Content-Type','text/html');
    res.end(req.url==='/' ? html : '');
});
await new Promise(r=>server.listen(0,'127.0.0.1',r));
const base=resolve('target');
mkdirSync(base,{recursive:true});
const dir=mkdtempSync(resolve(base,'webgl-'));
try {
    const child=spawn(process.env.CROSSWAVE_WEBGL_BROWSER,[
        '--headless','--no-first-run','--no-default-browser-check','--disable-background-networking',
        '--use-gl=angle','--use-angle=swiftshader','--enable-unsafe-swiftshader',
        '--user-data-dir='+dir,'--dump-dom','http://127.0.0.1:'+server.address().port+'/'
    ],{windowsHide:true,timeout:45000});
    let result='',err='';
    child.stdout.on('data',x=>result+=x);
    child.stderr.on('data',x=>err+=x);
    const code=await new Promise((r,j)=>{child.once('error',j);child.on('close',r)});
    console.log(result.slice(0,1500));
    if (code!==0 || !result.includes('<body>PASS '+cases.length+' ')) throw Error('WebGL validation failed '+err.slice(-1000));
} finally {
    server.close();
    rmSync(dir,{recursive:true,force:true,maxRetries:5});
}
