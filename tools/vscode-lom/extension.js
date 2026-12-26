'use strict';
const path = require('node:path');
const cp = require('node:child_process');
const project = require('./project');
const lang = require('./language');

function activate(context) {
    const v = require('vscode');
    const selector = { language: 'json', scheme: 'file' };
    const documents = new WeakMap();
    const indexes = new Map();
    const deadlines = new Map();
    const generations = new Map();
    const validated = new Map();
    const diagnostics = v.languages.createDiagnosticCollection('lom-modkit');
    context.subscriptions.push(diagnostics,{dispose(){ for (const t of deadlines.values()) clearTimeout(t); }});
    let contract;
    function executable() {
        if (!v.workspace.isTrusted) throw new Error('需要信任此工作区。');
        return project.editor(v.workspace.getConfiguration('lomModkit').inspect('executable')?.globalValue);
    }
    function contractFor(program) {
        if (contract?.program !== program) {
            const entry = { program, promise: Promise.all(['nodes','catalog'].map(group => project.invoke(program,'schema',group))) };
            contract = entry;
            entry.promise.catch(() => { if (contract === entry) contract = undefined; });
        }
        return contract.promise;
    }
    function parsed(doc) {
        const current = documents.get(doc);
        if (current?.version === doc.version) return current.data;
        const data = lang.index(doc.getText());
        documents.set(doc,{version:doc.version,data});
        return data;
    }
    const location = (doc,a,b) => new v.Range(doc.positionAt(a),doc.positionAt(b));
    const rootFor = doc => project.projectRoot(doc.uri.fsPath,v.workspace.getWorkspaceFolder(doc.uri)?.uri.fsPath);
    function indexFor(root) {
        if (!indexes.has(root)) {
            if (indexes.size >= 12) indexes.delete(indexes.keys().next().value);
            indexes.set(root,project.scan(root).catch(e => {indexes.delete(root);throw e;}));
        }
        return indexes.get(root);
    }
    function point(doc, nodeId) {
        const data = parsed(doc);
        const object = nodeId ? data.nodes.find(n => lang.value(n,'id') === nodeId) : data.root;
        const id = object?.values.get('id');
        return id ? location(doc,id.start,id.end) : location(doc,0,1);
    }
    async function documentFor(file) { return v.workspace.openTextDocument(v.Uri.file(file)); }
    const show = e => v.window.showErrorMessage('LoM Modkit  ' + e.message);
    const command = (name, fn) => context.subscriptions.push(v.commands.registerCommand('lomModkit.'+name,
        async () => {try {await fn(v.window.activeTextEditor);} catch(e){await show(e);}}));

    context.subscriptions.push(v.languages.registerCompletionItemProvider(selector,{
        async provideCompletionItems(doc,pos,cancel) {
            if (!v.workspace.isTrusted || cancel.isCancellationRequested) return [];
            const version = doc.version;
            const offset = doc.offsetAt(pos);
            const root = await rootFor(doc);
            if (!root || cancel.isCancellationRequested || version !== doc.version) return [];
            let program;
            try { program = executable(); } catch { return []; }
            const data = parsed(doc);
            const ctx = lang.at(data,offset);
            if (ctx.object?.metadata || (!ctx.node && !ctx.key)) return [];
            const [[schema,catalog],idx] = await Promise.all([contractFor(program),indexFor(root)]);
            if (!v.workspace.isTrusted || cancel.isCancellationRequested || version !== doc.version) return [];
            return lang.suggestions(data,ctx,schema,catalog,idx).map(row => {
                const kind = row.property ? v.CompletionItemKind.Field : v.CompletionItemKind.Value;
                const item = new v.CompletionItem(row.id,kind);
                item.detail = row.detail || 'LoM Modkit';
                const edit = lang.completionEdit(row,ctx,offset);
                item.range = location(doc,edit.start,edit.end);
                item.insertText = edit.text;
                return item;
            });
        }
    }, '"', ':', ','));

    context.subscriptions.push(v.languages.registerDefinitionProvider(selector,{
        async provideDefinition(doc,pos,cancel) {
            if (!v.workspace.isTrusted) return;
            const ctx = lang.at(parsed(doc),doc.offsetAt(pos));
            const t = lang.target(ctx);
            if (!t) return;
            if (t.type === 'node' && t.story === ctx.story &&
                parsed(doc).nodes.some(n => lang.value(n,'id') === t.id)) {
                return new v.Location(doc.uri,point(doc,t.id));
            }
            const root = await rootFor(doc);
            if (!root || cancel.isCancellationRequested) return;
            const idx = await indexFor(root);
            const file = t.type === 'asset' ? idx.assets.get(t.id)?.file :
                idx.stories.get(t.type === 'story' ? t.id : t.story)?.file;
            if (!file) return;
            const dest = await documentFor(file);
            if (t.type === 'node' && !parsed(dest).nodes.some(n => lang.value(n,'id') === t.id)) return;
            return new v.Location(dest.uri,point(dest,t.type === 'node' ? t.id : undefined));
        }
    }));

    async function validate(doc, automatic) {
        if (!doc || !v.workspace.isTrusted || doc.languageId !== 'json' || doc.uri.scheme !== 'file') return;
        const root = await rootFor(doc);
        if (!root) {
            if (!automatic) throw new Error('请打开包含 manifest.json 的 LoM 工程。');
            return;
        }
        const generation = (generations.get(root) || 0) + 1;
        generations.set(root,generation);
        const [data,idx] = await Promise.all([project.invoke(executable(),'preflight',root,'--profile','editing'),indexFor(root)]);
        if (generations.get(root) !== generation) return;
        const grouped = new Map();
        for (const issue of data.issues || []) {
            const file = idx.stories.get(issue.story_id)?.file || path.join(root,'manifest.json');
            if (!grouped.has(file)) grouped.set(file,{doc:await documentFor(file),items:[]});
            const group = grouped.get(file);
            const severity = issue.severity === 'error' ? v.DiagnosticSeverity.Error : v.DiagnosticSeverity.Warning;
            const diagnostic = new v.Diagnostic(point(group.doc,issue.node_id),issue.message,severity);
            diagnostic.source = 'LoM Modkit';
            diagnostic.code = issue.code;
            group.items.push(diagnostic);
        }
        if (generations.get(root) !== generation) return;
        for (const uri of validated.get(root) || []) diagnostics.delete(uri);
        const current = [];
        for (const entry of grouped.values()) {
            diagnostics.set(entry.doc.uri,entry.items);
            current.push(entry.doc.uri);
        }
        validated.set(root,current);
        if (!automatic) v.window.showInformationMessage('LoM Modkit  工程检查完成，' + (data.issues || []).length + ' 条提示。');
    }
    command('configure',async()=>{
        const result = await v.window.showOpenDialog({canSelectMany:false,canSelectFolders:false,openLabel:'选择 lom-editor'});
        if (result?.length) await v.workspace.getConfiguration('lomModkit').update('executable',
            project.editor(result[0].fsPath),v.ConfigurationTarget.Global);
    });
    command('validate',async editor=>{
        if (!editor) return;
        if (editor.document.isDirty && !await editor.document.save()) return;
        indexes.clear();
        await validate(editor.document,false);
    });
    command('open',async editor=>{
        if (!editor) return;
        const doc = editor.document;
        if (doc.isDirty && !await doc.save()) return;
        const root = await rootFor(doc);
        if (!root) throw new Error('请打开 LoM 工程中的章节。');
        const ctx = lang.at(parsed(doc),doc.offsetAt(editor.selection.active));
        const args = [root];
        if (ctx.story && parsed(doc).nodes.length) {
            args.push('--chapter',ctx.story);
            if (ctx.nodeId) args.push('--node',ctx.nodeId);
        }
        // Launch the user-configured binary directly. Only the project and
        // chapter/node arguments are passed. No shell or command string.
        const child = cp.spawn(executable(),args,{stdio:'ignore',windowsHide:false});
        child.on('error',show);
        child.unref();
    });
    context.subscriptions.push(v.workspace.onDidSaveTextDocument(async doc=>{
        if (doc.languageId !== 'json' || doc.uri.scheme !== 'file' || !v.workspace.isTrusted) return;
        const root = await rootFor(doc);
        if (!root) return;
        indexes.delete(root);
        if (!v.workspace.getConfiguration('lomModkit').get('validateOnSave',true)) return;
        try { executable(); } catch { return; }
        clearTimeout(deadlines.get(root));
        deadlines.set(root,setTimeout(()=>{
            deadlines.delete(root);
            validate(doc,true).catch(e=>{
                const d = new v.Diagnostic(location(doc,0,1),e.message,v.DiagnosticSeverity.Error);
                d.source='LoM Modkit';
                diagnostics.set(doc.uri,[d]);
                validated.set(root,[...(validated.get(root)||[]),doc.uri]);
            });
        },450));
    }));
    const files = v.workspace.createFileSystemWatcher('**/{story,stories,assets}/**/*.json');
    context.subscriptions.push(files, files.onDidCreate(()=>indexes.clear()),files.onDidDelete(()=>indexes.clear()),
        files.onDidChange(()=>indexes.clear()));
}
module.exports = {activate};
