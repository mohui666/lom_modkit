'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs/promises');
const { index, at, value, target, suggestions, replacement, completionEdit } = require('./language');
const { projectRoot, scan, invoke, editor } = require('./project');
const root = path.resolve(__dirname,'../../samples/showcase3');
const empty = { stories:new Map(), assets:new Map() };
const schema = { nodes:{say:{required:{text:'str'},optional:{portrait:'str',character:'str',voice:'str',mode:'mode'}}},
    enums:{ mode:['narrative','character'] } };

test('UTF-16 positions, escaped dialogue, branch goto and repeated targets',()=>{
    const text = JSON.stringify({id:'chapter',nodes:[{id:'intro',type:'say',text:'🏔️ {"id":"fake"}'},
        {id:'ask',type:'choice',options:[{text:'A',goto:'done'},{text:'B',goto:'done'}]},{id:'done',type:'end'}]});
    const data = index(text);
    assert.equal(data.nodes.length,3);
    assert.equal(at(data,text.indexOf('fake')).nodeId,'intro');
    const ctx = at(data,text.indexOf('done')+2);
    assert.deepEqual(target(ctx),{type:'node',story:'chapter',id:'done'});
    assert.equal(ctx.nodeId,'ask');
    assert.deepEqual(suggestions(data,ctx,schema,{},empty).map(i=>i.id),['intro','ask','done']);
    assert.equal(value(data.root,'id'),'chapter');
});

test('incomplete field, value, custom resource, portrait and enum completions',()=>{
    const base = '{"nodes":[{"id":"line","type":"say","text":"Hi","character":"user:hero",';
    const project = {stories:new Map(),assets:new Map([['hero',{type:'character',portraits:{laugh:'face.png'}}],
        ['dub',{type:'audio'}]])};
    function query(suffix) {
        const data = index(base+suffix);
        return suggestions(data,at(data,base.length+suffix.length),schema,{},project);
    }
    const keys=query('"por');
    assert.ok(keys.some(i=>i.id==='portrait' && i.property));
    assert.ok(!keys.some(i=>i.id==='text'));
    assert.deepEqual(query('"portrait":"').map(r=>r.id),['laugh']);
    assert.deepEqual(query('"voice":"user:').map(r=>r.id),['user:dub']);
    assert.deepEqual(query('"mode": ').map(r=>r.id),schema.enums.mode);
    assert.equal(replacement(keys.find(i=>i.id==='portrait'),{}),'"portrait": ""');
});

test('definition locations use chapter and asset IDs, not filenames',()=>{
    const text = '{"id":"intro","nodes":[{"type":"say","character":"user:x.rain"},{"type":"end","next_script":"market"}]}';
    const data=index(text);
    assert.deepEqual(target(at(data,text.indexOf('rain'))),{type:'asset',id:'x.rain'});
    assert.deepEqual(target(at(data,text.indexOf('market'))),{type:'story',id:'market'});
    assert.throws(()=>editor('lom-editor.exe'));
    assert.throws(()=>editor(path.resolve('something.cmd')));
});

test('finds real sample chapters and user assets',{skip:!require('node:fs').existsSync(root)},async()=>{
    const file=path.join(root,'story/gameplay.json');
    assert.equal(await projectRoot(file,root),root);
    const p = await scan(root);
    assert.equal(p.stories.get('gameplay').file,file);
    assert.equal(p.assets.get('showcase.courier_token').type,'item');
    const data=index(await fs.readFile(file,'utf8'));
    assert.ok(data.nodes.length > 10);
    assert.equal(value(data.nodes[0],'id'),'message1');
});


const official = require('../../rust/lom-core/data/schema.json');
const catalog = require('../../data/editor_data.json');
const ids = rows => rows.map(row => typeof row === 'string' ? row : row.id);
const visible = rows => ids(rows).filter(id => id.startsWith('user:'));
const choices = (doc,ctx,p,nodes=official,resources=catalog) => suggestions(doc,ctx,nodes,resources,p);
async function chapter(name) {
    return index(await fs.readFile(path.join(root,'story',name+'.json'),'utf8'));
}
function sample(doc,p,nodeId,key,ordinal=0) {
    const node = doc.nodes.find(n => value(n,'id') === nodeId);
    assert.ok(node,nodeId);
    const tokens = doc.strings.filter(t => !t.field && t.key === key && node.start < t.start && t.end < node.end);
    const t = typeof ordinal === 'string' ? tokens.find(t=>t.value===ordinal) : tokens[ordinal];
    assert.ok(t,nodeId+'.'+key+'['+ordinal+']');
    return choices(doc,at(doc,t.start+1),p);
}
function query(node,p=empty) {
    const text = JSON.stringify({id:'chapter',nodes:[node]});
    const offset = text.indexOf('|');
    assert.ok(offset>0);
    const doc = index(text.replace('|',''));
    return choices(doc,at(doc,offset),p);
}

test('Showcase stat.key, stat_set.key, stat_check.key and project talents',async()=>{
    const [p,doc] = await Promise.all([scan(root),chapter('gameplay')]);
    const stats = ids(catalog.stats);
    assert.ok(stats.includes('mental') && stats.includes('lover'));
    for (const node of ['stat1','stat_set1','stat_check1']) {
        assert.deepEqual(ids(sample(doc,p,node,'key')),stats,node);
    }
    for (const node of ['talent1','talent_check1']) {
        assert.deepEqual(ids(sample(doc,p,node,'talent')),[...ids(catalog.talents),'user:showcase.awakening']);
    }
    assert.deepEqual(ids(query({type:'custom_flag',key:'|'},p)),['拜访次数']);
    assert.deepEqual(ids(query({type:'stat',key:'|'},p)),stats);
    assert.deepEqual(ids(query({type:'not_a_stat',key:'|'},p)),[]);
});

test('item category, martial books, field-only consumables, shops and reward rows',async()=>{
    const [p,doc] = await Promise.all([scan(root),chapter('gameplay')]);
    const misc = [...ids(catalog.items_misc),'user:showcase.courier_token'];
    const books = [...ids(catalog.items_book),'user:showcase.lantern_breath'];
    for (const n of ['item_check1','item1','custom_shop1']) assert.deepEqual(ids(sample(doc,p,n,'item')),misc,n);
    assert.deepEqual(ids(sample(doc,p,'custom_shop1','item',1)),books);
    assert.deepEqual(ids(sample(doc,p,'custom_manual_grant','item')),books);
    assert.deepEqual(ids(sample(doc,p,'custom_tonic_use','item')),['user:showcase.clear_mind']);
    assert.deepEqual(ids(query({type:'item',kind:'special',item:'|'},p)),ids(catalog.items_special));
    assert.deepEqual(ids(query({type:'item_check',category:'consumable',item:'|'},p)).sort(),
        ['user:showcase.clear_mind','user:showcase.mending_pill']);
    assert.deepEqual(ids(sample(doc,p,'reward1','key')),ids(catalog.stats));
    assert.ok(ids(sample(doc,p,'reward1','key',1)).includes('sister1'));
    assert.deepEqual(ids(sample(doc,p,'reward1','key',2)),books);
    assert.ok(ids(sample(doc,p,'reward1','key',3)).includes('SHOWCASE3_ACTIVITY'));
    assert.deepEqual(ids(sample(doc,p,'activity1','key','mental')),ids(catalog.stats));
    assert.ok(ids(sample(doc,p,'activity1','key','SHOWCASE3_ACTIVITY')).includes('SHOWCASE3_ACTIVITY'));
});

test('parallel actions, speech cues, environment sounds and bound voices stay separate',async()=>{
    const [p,doc] = await Promise.all([scan(root),chapter('main')]);
    const music = [...ids(catalog.music),'user:showcase.lantern_theme'];
    const sound = [...ids(catalog.sounds),'user:showcase.lantern_chime','user:showcase.lin_greeting'].sort();
    assert.deepEqual(ids(sample(doc,p,'audio_preview_mix','name')),music);
    assert.deepEqual(ids(sample(doc,p,'audio_preview_mix','name',1)).sort(),sound);
    assert.deepEqual(ids(sample(doc,p,'courier_reply','name','user:showcase.lantern_chime')).sort(),sound);
    assert.deepEqual(ids(query({type:'sound',kind:'env',name:'|'},p)),ids(catalog.env_sounds));
    const greeting = 'user:showcase.lin_greeting';
    assert.ok(visible(query({type:'say',character:'user:showcase.lin_deng',voice:'|'},p)).includes(greeting));
    assert.ok(!visible(query({type:'say',character:'player',voice:'|'},p)).includes(greeting));
    assert.ok(visible(query({type:'say',inherit_dialog:true,character:'player',voice:'|'},p)).includes(greeting));
    assert.ok(!ids(query({type:'parallel',actions:[{type:'|'}]})).includes('branch'));
    assert.deepEqual(ids(query({type:'say',cues:[{type:'|'}]})).sort(),['pause','portrait','shock','sound']);
});

test('portrait variants, user characters, native and story affinity IDs',async()=>{
    const [p,doc,extra] = await Promise.all([scan(root),chapter('main'),chapter('portrait_extensions')]);
    const user = 'user:showcase.lin_deng';
    const actors = query({type:'show',character:'|'},p);
    assert.deepEqual(visible(actors),[user]);
    assert.ok(ids(actors).includes('special825'));
    assert.deepEqual(ids(sample(doc,p,'portrait_user','portrait',1)).sort(),['happy','normal']);
    const expressions = ids(sample(extra,p,'extra_tired','portrait'));
    assert.ok(expressions.includes('tired') && expressions.includes('sleep'));
    assert.deepEqual(ids(query({type:'show',character:'player',appearance:'original',portrait:'|'},p)),
        catalog.player_appearance_portraits.original);
    assert.deepEqual(ids(sample(doc,p,'story_profile_meet','character')).sort(),['story:special830',user]);
    const affinity = ids(query({type:'affinity_check',character:'|'},p));
    assert.ok(affinity.includes(user) && affinity.includes('story:special830') && affinity.includes('brother1'));
    assert.ok(!affinity.includes('special830') && !affinity.includes('story:brother1'));
    assert.deepEqual(visible(query({type:'say',highlight_characters:['player','|']},p)),[user]);
    assert.ok(visible(sample(doc,p,'event_book_manual_icon','key')).includes('user:showcase.lantern_breath'));
    assert.ok(visible(sample(doc,p,'custom_item_picture','key')).includes('user:showcase.courier_token'));
});

test('local condition fields, branch operands, dice sources and project flags',async()=>{
    const [p,doc] = await Promise.all([scan(root),chapter('main')]);
    const option = condition => query({type:'choice',options:[{text:'A',conditions:[condition]}]},p);
    assert.deepEqual(ids(sample(doc,p,'courier_choice','key')),ids(catalog.stats));
    assert.equal(option({type:'|'}).length,8);
    assert.ok(visible(option({type:'talent_check',talent:'|'})).includes('user:showcase.awakening'));
    assert.deepEqual(visible(option({type:'item_check',category:'misc',item:'|'})),['user:showcase.courier_token']);
    assert.deepEqual(ids(query({type:'branch',conditions:[{source:'stat',stat:'|'}]},p)),ids(catalog.stats));
    assert.deepEqual(ids(query({type:'branch',conditions:[{source:'flag_value',flag:'|'}]},p)),ids(catalog.game_flags));
    assert.ok(!ids(query({type:'branch',conditions:[{source:'|'}]},p)).includes('multiple'));
    assert.deepEqual(ids(sample(doc,p,'dice1','key')),ids(catalog.stats));
    assert.deepEqual(visible(sample(doc,p,'dice1','key',2)),['user:showcase.awakening']);
    assert.ok(ids(sample(doc,p,'branch1','flag')).includes('SHOWCASE3_REWARDED'));
    assert.deepEqual(ids(sample(doc,p,'courier_reply','choice')),['echo_showcase_letter']);
    const prefix = '{"nodes":[{"type":"choice","options":[{"conditions":[{"type":"stat_check","key":"mental"},{"type":"stat_check",';
    const data = index(prefix);
    const keys = ids(choices(data,at(data,prefix.length),p));
    assert.ok(keys.includes('key') && keys.includes('value'));
    assert.ok(!keys.some(k=>['id','goto','success','failure','options'].includes(k)));
});

test('battle lists, combat-only talents and native destinations',async()=>{
    const [p,doc,battle,finale] = await Promise.all([scan(root),chapter('combat_demo'),chapter('battle_demo'),chapter('finale')]);
    assert.deepEqual(ids(sample(doc,p,'combat1','key')),ids(catalog.combat_talents));
    assert.deepEqual(visible(sample(doc,p,'combat1','player_skills')),['user:showcase.lantern_strike']);
    assert.deepEqual(visible(sample(doc,p,'combat1','player_supports')),['user:showcase.lin_aid']);
    assert.deepEqual(ids(sample(doc,p,'combat1','speaker')),['player','enemy','player_guest','enemy_guest']);
    assert.deepEqual(ids(sample(battle,p,'battle1','friend_characters')).sort(),[...official.battle_characters].sort());
    assert.deepEqual(ids(sample(battle,p,'battle1','id','500')).sort(),[...official.battle_factions].sort());
    assert.deepEqual(ids(sample(finale,p,'death1','next')),official.enums.death_next);
    assert.equal(target(at(finale,finale.text.indexOf('"Title"')+2)),null);
});

test('duplicate fields, unclosed quotes, UTF-16 edit ranges and untrusted text',()=>{
    function edit(marked,id) {
        const offset = marked.indexOf('|');
        const doc = index(marked.replace('|',''));
        const ctx = at(doc,offset);
        const row = choices(doc,ctx,empty).find(x=>x.id===id);
        assert.ok(row,id);
        const result = completionEdit(row,ctx,offset);
        assert.ok(result.start<=offset && result.end>=offset);
        return doc.text.slice(0,result.start)+result.text+doc.text.slice(result.end);
    }
    const base = '{"nodes":[{"id":"🏔️","type":"stat",';
    const expected = base+'"key":"mental"}]}';
    assert.equal(edit(base+'"key":"lo|ver"}]}','mental'),expected);
    assert.equal(edit(base+'"key":"lo"|}]}','mental'),expected);
    assert.equal(edit(base+'"key":"lo|','mental'),base+'"key":"mental"');
    assert.equal(edit(base+'"k|ey":"mental"}]}','key'),expected);
    assert.equal(edit(base+'ke|','key'),base+'"key": ""');
    assert.equal(edit(base+'"ke|"','key'),base+'"key": ""');
    const duplicate = index(base+'"key":"lover","key":"mental",');
    for (const offset of [duplicate.text.lastIndexOf('"key"')+1,duplicate.text.length]) {
        assert.ok(!ids(choices(duplicate,at(duplicate,offset),empty)).includes('key'));
    }
    const text = JSON.stringify({nodes:[{type:'say',text:'user:showcase.lantern_theme'}]});
    assert.equal(target(at(index(text),text.indexOf('theme'))),null);
    assert.deepEqual(ids(query({type:'__proto__',constructor:'|'})),[]);
    assert.deepEqual(ids(query({type:'stat',_editor:{key:'|'}})),[]);
});

test('large chapters retain correct nested lookups and local unsaved flag references',()=>{
    const nodes = Array.from({length:3000},(_,i)=>({id:'n'+i,type:'flag',flag:'symbol'+i}));
    nodes.push({id:'last',type:'choice',options:[{text:'B',conditions:[{type:'flag_check',source:'mod',flag:''}]}]});
    const doc = index(JSON.stringify({nodes}));
    const ctx = at(doc,doc.text.lastIndexOf('""')+1);
    assert.equal(ctx.nodeId,'last');
    assert.equal(ctx.kind,'flag_check');
    const rows = ids(choices(doc,ctx,empty));
    assert.equal(rows.length,3000);
    assert.equal(rows.at(-1),'symbol2999');
    const cache = doc.symbols;
    assert.equal(choices(doc,ctx,empty).length,3000);
    assert.equal(doc.symbols,cache);
});

test('provider respects workspace trust, cancels stale requests and reuses contract and project caches',async()=>{
    // Load this extension's provider with a small API stand-in. No settings,
    // user extensions, processes or real VS Code installation are touched.
    let provider, changed, invalidate, invoked=0, scanned=0, reads=0;
    const skip = () => {};
    const userExe = path.resolve('lom-editor.exe');
    const workspace = {
        isTrusted:false, getWorkspaceFolder:()=>({uri:{fsPath:root}}),
        getConfiguration:()=>({inspect:()=>({globalValue:userExe,workspaceValue:path.resolve('workspace/lom-editor.exe')})}),
        onDidSaveTextDocument:skip,
        createFileSystemWatcher:()=>({onDidCreate:skip,onDidDelete:skip,onDidChange:fn=>{invalidate=fn;}})
    };
    const api = {
        workspace, commands:{registerCommand:skip},
        languages:{createDiagnosticCollection:skip,registerDefinitionProvider:skip,
            registerCompletionItemProvider:(selector,p)=>{assert.equal(selector.scheme,'file');provider=p;}},
        CompletionItemKind:{Field:1,Value:2},
        CompletionItem:class {constructor(id){this.id=id;}},
        Range:class {constructor(start,end){this.start=start;this.end=end;}}
    };
    const module = {exports:{}};
    const mock = {
        editor,
        async projectRoot(){reads++;if (changed) changed();return root;},
        async invoke(exe,command,group) {
            assert.equal(exe,userExe);
            assert.equal(command,'schema');
            invoked++;
            return group === 'nodes' ? official : catalog;
        },
        async scan(){scanned++;return empty;}
    };
    const modules = new Map([['node:path',path],['node:child_process',{}],['./project',mock],
        ['./language',require('./language')],['vscode',api]]);
    require('node:vm').runInNewContext(await fs.readFile(path.join(__dirname,'extension.js'),'utf8'),
        {module,require:name=>modules.get(name)});
    module.exports.activate({subscriptions:[]});
    const text='{"nodes":[{"type":"stat","key":"mental"}]}';
    const doc={version:1,uri:{fsPath:path.join(root,'story/gameplay.json')},
        getText:()=>text,offsetAt:i=>i,positionAt:i=>i};
    const ask = (cancel=false) => provider.provideCompletionItems(doc,text.indexOf('mental')+1,
        {isCancellationRequested:cancel});
    assert.equal((await ask()).length,0);
    workspace.isTrusted=true;
    assert.equal((await ask(true)).length,0);
    assert.equal(reads,0);
    changed = ()=>doc.version++;
    assert.equal((await ask()).length,0);
    assert.equal(invoked,0);
    changed = null;
    for (let i=0;i<3;i++) {
        const rows=await ask();
        const row=rows.find(r=>r.id==='lover');
        assert.equal(row.insertText,'lover');
        assert.equal(text.slice(row.range.start,row.range.end),'mental');
    }
    assert.equal(invoked,2);
    assert.equal(scanned,1);
    invalidate();
    await ask();
    assert.equal(scanned,2);
    assert.equal(invoked,2);
});

test('compiler contract, resources and preflight via native editor',{skip:!process.env.LOM_EDITOR},async()=>{
    const [nodes,catalog,result]=await Promise.all([
        invoke(process.env.LOM_EDITOR,'schema','nodes'),invoke(process.env.LOM_EDITOR,'schema','catalog'),
        invoke(process.env.LOM_EDITOR,'preflight',root,'--profile','editing')]);
    assert.ok(Object.keys(nodes.nodes).length>=73);
    const data=index('{"nodes":[{"id":"a","type":"say","character":"');
    const ctx=at(data,data.text.length);
    assert.ok(suggestions(data,ctx,nodes,catalog,empty).some(i=>i.id==='artist1'));
    const p = await scan(root);
    let checked = 0;
    for (const [story,entry] of p.stories) {
        const doc = index(await fs.readFile(entry.file,'utf8'));
        for (const token of doc.strings) {
            if (token.field || !/^(user:|story:)/.test(token.value)) continue;
            const ctx = at(doc,token.start+1);
            assert.ok(ids(choices(doc,ctx,p,nodes,catalog)).includes(token.value),
                [story,ctx.nodeId,ctx.key,token.value].join(' '));
            if (token.value.startsWith('user:')) {
                const t = target(ctx);
                assert.ok(t?.type === 'asset' && p.assets.has(t.id));
            }
            checked++;
        }
    }
    assert.ok(checked >= 50);
    assert.ok(catalog.combat_supports.some(row => row.id === 'C011_1'));
    assert.ok(catalog.combat_effects.some(row => row.id === 'S104'));
    assert.ok(Array.isArray(result.issues));
    assert.equal(result.ok,true);
});
