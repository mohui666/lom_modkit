'use strict';

// A small tolerant JSON index. Keep offsets in UTF-16 for VS Code. Strings
// containing a brace, escaped quote or JSON-looking dialogue are data.
function index(text) {
    const objects = [];
    const containers = [];
    const strings = [];
    const stack = [];
    const pattern = /"(?:\\[\s\S]|[^"\\\r\n])*(?:"|$)|[{}\[\],:]|[^\s{}\[\],:"]+/gm;
    let root;
    for (const match of text.matchAll(pattern)) {
        const start = match.index;
        const token = match[0];
        const end = start + token.length;
        const top = stack.at(-1);
        if (token === '{' || token === '[') {
            const object = { start, end: text.length, array: token === '[', parent: top,
                role: top?.array ? top.role : top?.key || '', values: new Map(), fields: new Set(), key: '' };
            if (top?.metadata || top?.key === '_editor') object.metadata = true;
            if (!root) root = object;
            containers.push(object);
            if (!object.array) objects.push(object);
            stack.push(object);
        } else if (token === '}' || token === ']') {
            const closed = stack.pop();
            if (closed) closed.end = end;
        } else if (top && token === ',') {
            top.key = '';
        } else if (top && token.startsWith('"')) {
            const complete = token.length > 1 && token.endsWith('"');
            let value;
            try { value = JSON.parse(complete ? token : token + '"'); }
            catch { continue; }
            const field = !top.array && (!top.key && /^\s*:/.test(text.slice(end, end + 128)));
            const item = { start, end, value, complete, field, key: top.array ? top.role : top.key, parent: top };
            strings.push(item);
            if (field) {
                top.key = value;
                if (top.fields.has(value)) (top.duplicates ??= new Set()).add(value);
                top.fields.add(value);
            }
            else if (!top.array && top.key) top.values.set(top.key, item);
        } else if (top && !top.array && (token === 'true' || token === 'false')) {
            top.values.set(top.key,{start,end,value:token === 'true'});
        }
    }
    const nodes = objects.filter(o => o.parent?.array && o.role === 'nodes' && o.parent.parent === root);
    return { root, nodes, strings, objects, containers, text };
}

function value(object, name) { return object?.values.get(name)?.value; }
// Containers are ordered by their opening delimiters. Find the last opener,
// then walk just its ancestors instead of scanning a whole chapter per lookup.
function previous(items, offset) {
    let low = 0, high = items.length;
    while (low < high) {
        const mid = (low + high) >>> 1;
        if (items[mid].start <= offset) low = mid + 1;
        else high = mid;
    }
    return items[low - 1];
}
function at(parsed, offset) {
    let container = previous(parsed.containers,offset);
    while (container && container.end < offset) container = container.parent;
    const object = container?.array ? container.parent : container;
    let node = object;
    while (node && !(node.role === 'nodes' && node.parent?.array && node.parent.parent === parsed.root)) {
        node = node.parent;
    }
    const prior = previous(parsed.strings,offset);
    const token = prior && prior.end >= offset ? prior : undefined;
    const prefix = parsed.text.slice(Math.max(0, offset - 160), offset);
    const partial = /"([^"\s]+)"\s*:\s*(?:"[^"\n]*)?$/.exec(prefix);
    const key = container?.array ? container.role : token && !token.field ? token.key : partial?.[1];
    const field = !container?.array && !!(token?.field || (!key && /(?:^|[,{])\s*"?[\w-]*"?$/.test(prefix)));
    const outer = value(node,'type');
    const role = object === node ? '' : object?.role;
    const nested = (outer === 'parallel' && role === 'actions') ||
        (outer === 'choice' && role === 'conditions') || (outer === 'say' && role === 'cues');
    const wordStart = !token && field ? offset - /[\w-]*$/.exec(prefix)[0].length : offset;
    return { object, node, token, field, key, wordStart, story: value(parsed.root, 'id'),
        role, outer, nested, kind: nested ? value(object,'type') : outer, nodeId: value(node, 'id') };
}

const jumps = new Set(['start', 'goto', 'next', 'win', 'lose', 'draw', 'success', 'failure',
    'default', 'on_success', 'on_failure', 'target_node', 'node', 'goto_大成功', 'goto_成功', 'goto_失败']);
const scripts = new Set(['entry', 'script', 'next_script', 'story', 'script_id']);
function isJump(ctx) {
    return jumps.has(ctx.key) && !(ctx.key === 'next' && ['death','goto_scene'].includes(ctx.kind));
}
function target(ctx) {
    if (ctx.object?.metadata || !ctx.token || ctx.field || !ctx.token.value) return null;
    const id = ctx.token.value;
    if (id.startsWith('user:') && customKinds(slot(ctx)).length) return { type: 'asset', id: id.slice(5) };
    if (scripts.has(ctx.key)) return { type: 'story', id };
    if (isJump(ctx)) return { type: 'node', id,
        story: value(ctx.object, 'story') || value(ctx.object, 'script') || ctx.story };
    return null;
}

// The same JSON property can mean different things: e.g. reward.key is
// determined by that entry's kind, while stat_check.key is always a stat.
const standard = {
    character: 'characters', affinity: 'affinity_characters', position: 'positions',
    view: 'views', stat: 'stats', game_flag: 'game_flags', dialog: 'menu_dialogs',
    effect: 'effects', check: 'dice_checks', music: 'music', sound: 'sounds', env: 'env_sounds',
    combat_id: 'combat_ids', battle_id: 'battle_ids', talent: 'talents', battle_skill: 'battle_skills',
    ending: 'ending_ids', death: 'death_ids', enemy: 'enemy_teams', combat_talent: 'combat_talents',
    support: 'combat_supports', combat_effect: 'combat_effects', map: 'free_positions'
};
const rewards = new Set(['entries','success_rewards','failure_rewards']);
const itemCategories = ['book','misc','special','consumable'];
const kinds = {
    character: ['character'], affinity: ['character'], profile: ['character'], talent: ['talent'],
    book: ['martial'], misc: ['item'], special: ['item'], consumable: ['item'], item: ['martial','item'],
    music: ['audio'], sound: ['audio'], env: ['audio'], voice: ['audio'], image: ['image'],
    menu_background: ['image'], picture: ['image','item','martial'], support: ['support'], skill: ['skill']
};
const symbolFields = {
    flag: 'flag', flag_check: 'flag', mod_quest: 'quest', quest_check: 'quest',
    custom_flag: 'custom_flag', custom_flag_check: 'custom_flag',
    persistent_var: 'persistent', persistent_check: 'persistent'
};
function collectSymbols(symbols, nodes, get = (row,k) => row?.[k]) {
    function remember(group, key) {
        if (typeof key !== 'string' || !key || key.length > 128) return;
        if (!symbols.has(group)) symbols.set(group,new Set());
        const seen = symbols.get(group);
        if (seen.size < 4096) seen.add(key);
    }
    function record(n, role) {
        const type = get(n,'type');
        const group = typeof type === 'string' && Object.hasOwn(symbolFields,type) && symbolFields[type];
        if (group && !(type === 'flag_check' && get(n,'source') !== 'mod')) {
            remember(group,get(n,group === 'flag' || group === 'quest' ? group : 'key'));
        }
        if ((type === 'branch' || role === 'conditions') && get(n,'source') === 'mod') {
            remember('flag',get(n,'flag'));
        }
        if (rewards.has(role) && get(n,'kind') === 'flag') remember('flag',get(n,'key'));
        if (role === 'options') remember('remember',get(n,'remember'));
        if (type === 'overlay') remember('slot',get(n,'slot'));
        if (type === 'effect') remember('tag',get(n,'tag'));
        if (type === 'develop') remember('develop',get(n,'key'));
    }
    for (const n of nodes) {
        // Index recognized child lists only. Never interpret arbitrary metadata as nodes.
        if (get === value) {
            if (!n.metadata && n.parent?.array && symbolLists.includes(n.role)) record(n,n.role);
        } else {
            record(n,'nodes');
            for (const role of symbolLists) {
                if (role !== 'nodes' && Array.isArray(n?.[role])) {
                    for (const row of n[role]) record(row,role);
                }
            }
        }
    }
}
const symbolLists = ['nodes','actions','options','conditions',...rewards];
const symbolGroups = new Set([...Object.values(symbolFields),'develop','remember','slot','tag']);
function itemCategory(ctx) {
    const category = value(ctx.object,'category') || value(ctx.object,'kind');
    return itemCategories.includes(category) ? category : 'item';
}
function slot(ctx) {
    const {key:k,kind,object,role} = ctx;
    const kindOf = value(object,'kind');
    const source = value(object,'source');
    if (k === 'name') {
        if (kind === 'sound') return kindOf === 'env' ? 'env' : 'sound';
        if (kind === 'music') return 'music';
        if (kind === 'effect' || (kind === 'render_priority' && value(object,'target') === 'effect')) return 'effect';
    }
    if (k === 'item') return kind === 'use_item' ? 'consumable' : itemCategory(ctx);
    if (k === 'key') {
        if (rewards.has(role)) return kindOf === 'item' ? itemCategory(ctx) : kindOf;
        if (kind === 'dice' && role === 'modifiers') return source;
        if (kind === 'custom_shop' && role === 'condition') return source === 'mod' ? 'flag' : undefined;
        if (kind === 'combat' && ['talents','player_talents'].includes(role)) return 'combat_talent';
        if (['stat','stat_check','stat_set'].includes(kind) || (kind === 'develop' && role === 'stats')) return 'stat';
        if (kind === 'battle_skill') return 'battle_skill';
        if (kind === 'cg' && ['picture','event','big','item'].includes(kindOf)) return 'picture';
        if (kind === 'goto_scene') {
            const scene = value(object,'scene');
            if (scene === 'End') return 'ending';
            if (scene === 'GameOver') return 'death';
        }
        if (Object.hasOwn(symbolFields,kind)) return symbolFields[kind];
    }
    if (k === 'flag') {
        if (kind === 'game_flag' || source === 'flag_value') return 'game_flag';
        if (kind === 'flag' || source === 'mod') return 'flag';
        // Native checkpoint switches and conditions are distinct from GameFlag IDs.
        return undefined;
    }
    if (['when_flag_set','when_flag_clear'].includes(k)) return 'flag';
    if (k === 'quest') return 'quest';
    if (k === 'choice' && role === 'rules') return 'remember';
    if (k === 'death_id') return 'death';
    if (k === 'from_project') return 'develop';
    if (k === 'slot' || k === 'tag') return k;
    if (k === 'character') {
        if (kind === 'character_profile') return 'profile';
        if (['affinity','affinity_check'].includes(kind) || role === 'address') return 'affinity';
        return 'character';
    }
    if (k === 'when_affinity') return 'affinity';
    if (['mood_character','highlight_characters','exclude_characters'].includes(k)) return 'character';
    if (k === 'position') {
        if (kind === 'free_trigger') return 'map';
        if (kind !== 'overlay') return 'position';
    }
    if (kind === 'move' && (k === 'from' || k === 'to')) return 'position';
    if (kind === 'battle') {
        if (k === 'friend_faction' || k === 'enemy_faction') return 'faction';
        if (k === 'id' && ['friend_factions','enemy_factions'].includes(role)) return 'faction';
        if (['friend_characters','enemy_characters'].includes(k)) return 'battle_character';
    }
    if (kind === 'combat') {
        if (k === 'background') return 'combat_background';
        if (['player_supports','enemy_supports'].includes(k)) return 'support';
        if (['player_skills','enemy_skills'].includes(k)) return 'skill';
        if (['player_effects','enemy_effects'].includes(k)) return 'combat_effect';
    }
    if (role === 'menu_appearance' && k === 'background') return 'menu_background';
    if (k === 'image' || (kind === 'develop' && k === 'icon')) return 'image';
    if (['view','music','voice','stat','talent','dialog','effect','check','enemy',
        'combat_id','battle_id','game_flag','ending','death','portrait'].includes(k)) return k;
    return undefined;
}
function resources(group) {
    if (group === 'item') return ['items_book','items_misc','items_special'];
    if (['book','misc','special'].includes(group)) return ['items_' + group];
    if (group === 'combat_background') return ['views','combat_backgrounds'];
    if (group === 'menu_background') return ['views'];
    return Object.hasOwn(standard,group) ? [standard[group]] : [];
}
function customKinds(group) { return Object.hasOwn(kinds,group) ? kinds[group] : []; }
function compatible(asset, group, ctx) {
    if (asset.type === 'character') return !asset.extends;
    if (asset.type === 'item') {
        if (group === 'picture') return true;
        return (group === 'item' || (asset.category || 'misc') === group)
            && (ctx.kind !== 'use_item' || (asset.use_in || 'field') === 'field');
    }
    if (asset.type === 'audio') {
        if (group !== 'voice') return (asset.audio_kind || 'sound') === group;
        const who = value(ctx.object,'character');
        const bound = who && value(ctx.object,'inherit_dialog') !== true
            && ['character','think'].includes(value(ctx.object,'mode') || 'character');
        return !bound || !asset.character || asset.character === who;
    }
    return true;
}

// These lists are the constrained subtypes in lom-core/parallel.rs,
// cues.rs and validate.rs, not independent top-level steps.
const parallel = ['show','portrait','hide','move','face','focus','offset','rotate','dim',
    'shock','mood','scene','background','custom_cg','overlay','effect','camera','transition',
    'mask','dayenv','music','sound','wait','render_priority'];
const cues = { portrait:{character:'str',portrait:'str'}, sound:{name:'str'},
    pause:{duration:'num'}, shock:{character:'str',duration:'num'} };
function childTypes(ctx, schema) {
    if (ctx.role === 'actions') return parallel.filter(k => Object.hasOwn(schema.nodes || {},k));
    if (ctx.role === 'conditions') return (schema.check_types || []).filter(k => k.endsWith('_check'));
    return Object.keys(cues);
}
function fieldsFor(ctx, spec, schema) {
    const {kind,role,object,node} = ctx;
    if (object === node && node) {
        const fields = {id:'idstr',type:'str',...spec?.required,...spec?.optional};
        if (spec && !schema.no_goto_types?.includes(kind)) fields.goto = 'idstr';
        return fields;
    }
    if (ctx.nested) {
        if (role === 'cues') return {type:'str',word:'str',at:'num',...(Object.hasOwn(cues,kind) ? cues[kind] : {})};
        const fields = {type:'str',...spec?.required,...spec?.optional};
        if (role === 'actions') fields.start_delay = 'num';
        else {
            delete fields.success;
            delete fields.failure;
        }
        return fields;
    }
    if (role === 'options' && kind === 'choice') {
        return {text:'str',goto:'idstr',remember:'str',conditions:'list',match:'str',
            kind:'str',action:'num',contribution:'num'};
    }
    if (kind === 'branch' && role === 'conditions') {
        const source = value(object,'source');
        const subject = source === 'stat' ? 'stat' : 'flag';
        if (!source) return {source:'branch_source'};
        if (source === 'mod' || source === 'condition') return {source:'branch_source',flag:'str',invert:'bool'};
        return {source:'branch_source',[subject]:'str',op:'check_op',value:'num'};
    }
    if (kind === 'branch' && role === 'cases') {
        const numeric = ['stat','game','flag_value'].includes(value(node,'source'));
        return {value:'num',goto:'idstr',...(numeric ? {op:'check_op'} : {})};
    }
    if (rewards.has(role) && ['reward','activity','result_screen'].includes(kind)) {
        const type = value(object,'kind');
        const fields = {kind:'reward_kind',key:'idstr'};
        if (type === 'item') fields.category = 'item_kind';
        if (type !== 'flag') fields.amount = 'num';
        return fields;
    }
    if (kind === 'custom_shop') {
        if (role === 'items') return {item:'idstr',category:'shop_item_kind',count:'num',condition:'object'};
        if (role === 'condition') return {source:'shop_condition_source',key:'idstr',invert:'bool'};
    }
    if (kind === 'choice' && role === 'menu_appearance') {
        return {background:'str',character:'str',portrait:'str'};
    }
    if (kind === 'dice' && role === 'modifiers') {
        const fields = {source:'str',value:'num',name:'str',status:'str'};
        if (value(object,'source') !== 'fixed') Object.assign(fields,
            {key:'idstr',op:'check_op',threshold:'num',multiplier:'num'});
        return fields;
    }
    if (kind === 'combat') {
        if (role === 'round_dialogues') return {round:'num',speaker:'str',character:'str',text:'str'};
        if (role === 'talents' || role === 'player_talents') return {key:'idstr',level:'num'};
    }
    if (kind === 'battle' && ['friend_factions','enemy_factions'].includes(role)) return {id:'idstr',people:'num'};
    if (kind === 'develop' && role === 'stats') return {key:'idstr',delta:'num'};
    return {};
}
function enumFor(ctx, fields, enums) {
    const {key,kind,role,object} = ctx;
    if (!Object.hasOwn(fields,key)) return [];
    if (key === 'source' && role === 'conditions' && kind === 'branch') {
        return enums.branch_source?.filter(s => s !== 'multiple');
    }
    if (key === 'match' && ['branch','choice'].includes(kind)) return ['all','any'];
    if (kind === 'dice' && role === 'modifiers') {
        if (key === 'source') return ['fixed','stat','talent','affinity'];
        if (key === 'op') return [...(enums.check_op || []),'~='];
    }
    if (kind === 'combat' && key === 'speaker') return ['player','enemy','player_guest','enemy_guest'];
    if (kind === 'choice' && key === 'kind') {
        return ['event','default','talk','combat','battle','shop','move','change','exit'];
    }
    if (kind === 'show' && key === 'appearance' && value(object,'character') === 'player') {
        return ['game','original','beautified'];
    }
    return enums[fields[key]];
}
function portraits(ctx, catalog, project, fill) {
    const who = value(ctx.object,'character');
    if (typeof who !== 'string' || !who) return;
    function user(asset) {
        if (asset?.type !== 'character') return;
        const p = asset.portraits;
        if (p && typeof p === 'object') fill(Array.isArray(p) ? p : Object.keys(p));
    }
    if (who.startsWith('user:')) return user(project.assets.get(who.slice(5)));
    const appearance = value(ctx.object,'appearance');
    const override = who === 'player' && ['original','beautified'].includes(appearance)
        ? catalog.player_appearance_portraits?.[appearance] : undefined;
    fill(override || catalog.characters?.find(c => c.id === who)?.portraits);
    if (ctx.role !== 'menu_appearance' && !(who === 'player' && appearance === 'original')) {
        for (const asset of project.assets.values()) if (asset.extends === who) user(asset);
    }
}
// Story-only relationships use a prefixed reference. The native relationship
// aliases omitted by the picker match character_profile::uses_native_affinity.
const nativeAliases = new Set(['player','girl2_3_1','girl2_4','girl5_11','special215_1','special805_0','special831']);
function storyActors(group, catalog, project, add) {
    const native = new Set(catalog.affinity_characters || []);
    const isStory = id => typeof id === 'string' && id && !nativeAliases.has(id) && !native.has(id);
    if (group === 'profile') {
        for (const asset of project.assets.values()) {
            if (asset.type === 'character' && asset.hasProfile && isStory(asset.extends)) {
                add('story:' + asset.extends,asset.name);
            }
        }
    } else {
        for (const actor of catalog.characters || []) {
            if (isStory(actor.id) && actor.id !== actor.name && !actor.id.startsWith('user:')) {
                add('story:' + actor.id,actor.name);
            }
        }
    }
}
function suggestions(parsed, ctx, schema, catalog, project) {
    if (ctx.object?.metadata) return [];
    const out = new Map();
    const add = (id, detail, property = false, tag = '') => {
        if (typeof id === 'string' && id && !out.has(id)) {
            out.set(id, { id, detail:typeof detail === 'string' ? detail : '', property, tag });
        }
    };
    const fill = items => {
        if (!Array.isArray(items)) return;
        for (const row of items) {
            if (typeof row === 'string') add(row, '');
            else if (row && typeof row === 'object') add(row.id, row.name || row.description || '');
        }
    };
    const spec = Object.hasOwn(schema.nodes || {},ctx.kind) ? schema.nodes[ctx.kind] : undefined;
    const fields = fieldsFor(ctx,spec,schema);
    if (ctx.field && ctx.node && ctx.object) {
        for (const [name, tag] of Object.entries(fields)) {
            const editing = ctx.token?.field && name === ctx.token.value && !ctx.object.duplicates?.has(name);
            if (!ctx.object.fields.has(name) || editing) {
                const required = (ctx.object === ctx.node || ctx.nested) && Object.hasOwn(spec?.required || {},name);
                add(name, (required ? '必填  ' : '') + tag, true, tag);
            }
        }
    } else if (ctx.key === 'type' && ctx.node) {
        if (ctx.object === ctx.node) fill(Object.keys(schema.nodes || {}));
        else if (ctx.nested) fill(childTypes(ctx,schema));
    } else if (isJump(ctx)) {
        for (const n of parsed.nodes) add(value(n,'id'),value(n,'text') || value(n,'type'));
    } else if (scripts.has(ctx.key)) {
        for (const [id,s] of project.stories) add(id,s.title);
    } else {
        fill(enumFor(ctx,fields,schema.enums || {}));
        const group = slot(ctx);
        for (const key of resources(group)) fill(catalog[key]);
        if (group === 'affinity' || group === 'profile') storyActors(group,catalog,project,add);
        if (group === 'portrait') portraits(ctx,catalog,project,fill);
        if (group === 'faction' || group === 'battle_character') {
            const faction = group === 'faction';
            const permitted = schema[faction ? 'battle_factions' : 'battle_characters'];
            const allowed = new Set(permitted);
            fill(catalog[faction ? 'battle_factions' : 'characters']?.filter(row => allowed.has(row.id)));
            fill(permitted);
        }
        if (symbolGroups.has(group)) {
            if (!parsed.symbols) {
                parsed.symbols = new Map();
                collectSymbols(parsed.symbols,parsed.objects,value);
            }
            for (const id of parsed.symbols.get(group) || []) add(id,'本章');
            for (const id of project.symbols?.get(group) || []) add(id,'本工程');
        }
        const allowed = customKinds(group);
        if (allowed.length) {
            for (const [id,asset] of project.assets) {
                if (allowed.includes(asset.type) && compatible(asset,group,ctx)) add('user:' + id,asset.name);
            }
        }
    }
    return [...out.values()];
}

function replacement(row, ctx) {
    if (ctx.token?.complete) return JSON.stringify(row.id).slice(1,-1);
    const name = JSON.stringify(row.id);
    if (!row.property) return name;
    const template = { bool: 'false', num: '0', list: '[]', object: '{}', expr: '{}', say_font_size: '0', say_text_speed: '0' };
    return name + ': ' + (Object.hasOwn(template,row.tag) ? template[row.tag] : '""');
}
function completionEdit(row, ctx, offset) {
    const tok = ctx.token;
    // Keep an existing colon/value intact. VS Code requires the replacement
    // range to include the caret, including just after a closing quote.
    if (tok?.complete && (!row.property || tok.field)) {
        if (tok.start < offset && offset < tok.end) {
            return {start:tok.start+1,end:tok.end-1,text:replacement(row,ctx)};
        }
        return {start:tok.start,end:tok.end,text:JSON.stringify(row.id)};
    }
    const start = tok?.start ?? ctx.wordStart ?? offset;
    return {start,end:tok?.complete ? tok.end : offset,text:replacement(row,{})};
}
module.exports = { index, value, at, target, suggestions, replacement, completionEdit, collectSymbols };
