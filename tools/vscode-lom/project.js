'use strict';
const fs = require('node:fs/promises');
const path = require('node:path');
const { execFile } = require('node:child_process');
const { collectSymbols } = require('./language');

const editor = program => {
    if (!program || !path.isAbsolute(program) || !/^lom-editor(?:\.exe)?$/i.test(path.basename(program))) {
        throw new Error('请通过 “LoM Modkit 选择编辑器程序” 指定本机 lom-editor。');
    }
    return program;
};
function invoke(program, ...args) {
    return new Promise((resolve, reject) => {
        execFile(editor(program), ['--cli', ...args, '--json'],
            { windowsHide: true, timeout: 90000, maxBuffer: 48 * 1024 * 1024, encoding: 'utf8' },
            (error, stdout, stderr) => {
                let result;
                try { result = JSON.parse(stdout); }
                catch { reject(new Error((stderr || error?.message || '编辑器未返回 JSON').slice(0,1000))); return; }
                if ((error || result.ok === false) && !Array.isArray(result.issues)) {
                    reject(new Error(result.errors?.join('\n') || result.message || error?.message || '检查失败'));
                } else resolve(result);
            });
    });
}

async function meta(file, maxSize = 2097152) {
    try {
        const info = await fs.lstat(file);
        if (!info.isFile() || info.size > maxSize) return undefined;
        return JSON.parse((await fs.readFile(file,'utf8')).replace(/^\uFEFF/,''));
    } catch { return undefined; }
}
async function projectRoot(file, boundary) {
    let dir = path.dirname(file);
    for (let i=0; i<=6; i++) {
        if (boundary && (path.relative(boundary,dir).startsWith('..') || path.isAbsolute(path.relative(boundary,dir)))) break;
        const manifest = await meta(path.join(dir,'manifest.json'));
        if (manifest?.id && (manifest.entry || manifest.story_schema || manifest.package_format === 3)) return dir;
        if (path.dirname(dir) === dir || dir === boundary) break;
        dir = path.dirname(dir);
    }
    return undefined;
}
async function entries(dir) {
    try {
        if (!(await fs.lstat(dir)).isDirectory()) return [];
        return await fs.readdir(dir,{withFileTypes:true});
    } catch { return []; }
}
async function scan(root) {
    const stories = new Map();
    const assets = new Map();
    const symbols = new Map();
    // Read metadata only. Never follow directory junctions or read image,
    // audio or Lua files from the workspace.
    async function visit(dir, depth, kind) {
        if (!depth) return;
        for (const d of await entries(dir)) {
            const file = path.join(dir,d.name);
            if (d.isDirectory()) {
                await visit(file,depth-1,kind);
            } else if (d.isFile() && d.name.endsWith('.json')) {
                if (kind === 'story') {
                    const s = await meta(file,32*1024*1024);
                    if (typeof s?.id === 'string' && Array.isArray(s.nodes)) {
                        stories.set(s.id,{file,title:s.title});
                        collectSymbols(symbols, s.nodes);
                    }
                } else if (d.name === 'content.json') {
                    const a = await meta(file);
                    if (typeof a?.id === 'string' && typeof a.type === 'string') {
                        // Keep just the reference metadata. A portrait extension belongs
                        // to its original actor, and an item/audio ID has a subtype.
                        const { type, name, portraits, category, audio_kind, character, use_in } = a;
                        const hasProfile = [a.biography,a.social_thumbnail].some(x => typeof x === 'string' && x.trim())
                            || (Array.isArray(a.biography_pages) && a.biography_pages.length > 0)
                            || Object.hasOwn(a,'lover_id') || Object.hasOwn(a,'initially_known');
                        assets.set(a.id,{file,type,name,portraits,category,audio_kind,character,
                            use_in,extends:a.extends,hasProfile});
                    }
                }
            }
        }
    }
    for (const dir of ['story','stories']) await visit(path.join(root,dir),4,'story');
    await visit(path.join(root,'assets'),5,'asset');
    return {root,stories,assets,symbols};
}
module.exports = { projectRoot, scan, invoke, editor };
