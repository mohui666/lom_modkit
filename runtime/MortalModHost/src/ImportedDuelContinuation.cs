using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using Fungus;
using HarmonyLib;
using MoonSharp.Interpreter;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    /// <summary>Only portable state crosses the native Story/Combat boundary.</summary>
    internal sealed class ImportedDuelContinuation
    {
        private static readonly FieldInfo Characters = AccessTools.Field(typeof(CharacterPlaceholder), "_characters");
        private static readonly FieldInfo Portraits = AccessTools.Field(typeof(StoryCharacterController), "_dicPortrait");
        private static readonly FieldInfo OriginPortrait = AccessTools.Field(typeof(StoryCharacterController), "_originPortrait");
        private static readonly FieldInfo ViewImage = AccessTools.Field(typeof(ViewFlowchartController), "_viewImage");
        private static readonly FieldInfo ViewRenderer = AccessTools.Field(typeof(StoryViewImage), "_spriteRenderer");
        private static readonly FieldInfo Views = AccessTools.Field(typeof(StoryViewImage), "_dicView");
        private const BindingFlags DialogProperties = BindingFlags.Instance | BindingFlags.Public | BindingFlags.DeclaredOnly;
        private static readonly PropertyInfo[] SayDialogs = typeof(SayDialogPlaceholder).GetProperties(DialogProperties);
        private static readonly PropertyInfo[] MenuDialogs = typeof(MenuDialogPlaceholder).GetProperties(DialogProperties);

        internal string RegisteredName { get; }
        private readonly string _originalName;
        private readonly string _scheduledName;
        private readonly string _slot;
        private readonly string _node;
        private readonly DynValue _snapshot;
        private bool _restoring;

        private ImportedDuelContinuation(string registeredName, string originalName, string scheduledName, string slot,
            string node, DynValue snapshot)
        {
            RegisteredName = registeredName;
            _originalName = originalName;
            _scheduledName = scheduledName;
            _slot = slot;
            _node = node;
            _snapshot = snapshot;
        }

        internal static ImportedDuelContinuation Pending
        {
            get { return GameplaySession.TransientContinuation as ImportedDuelContinuation; }
        }

        internal bool MatchesEntry(string name)
        {
            return IsCurrentSlot() && (name == _scheduledName || name == RegisteredName);
        }

        private bool IsCurrentSlot()
        {
            return SaveSystem.Instance != null && SaveSystem.Instance.CurrentSlot == _slot;
        }

        internal static void Suspend(ModPackage package, string story, string node, string registeredName,
            string originalName, DynValue scriptState, LuaManager manager)
        {
            try
            {
                string slot = SaveSystem.Instance?.CurrentSlot;
                string scheduledName = manager?.ScriptName;
                // SetNextScript writes CurrentStoryScript before the current Lua
                // chunk finishes. Keep that native destination separately from
                // the package and source chapter that own this continuation.
                if (string.IsNullOrEmpty(slot) || !VanillaStoryPatch.ValidTarget(scheduledName)
                    || (scheduledName != originalName
                        && Resources.Load<TextAsset>("Story/ChineseTraditional/" + scheduledName) == null))
                    throw new InvalidOperationException("当前存档槽或原版章节身份无法确认");
                if (scriptState.Type != DataType.Table)
                    throw new InvalidOperationException("缺少结构化剧情状态");

                CaptureStage(scriptState.Table, manager);
                DynValue data = new PortableState(new Script(CoreModules.None)).Copy(scriptState, "章节状态");
                GameplaySession.AttachTransientContinuation(package, story, node,
                    new ImportedDuelContinuation(registeredName, originalName, scheduledName, slot, node, data));
                LuaManagerPatch.Log?.LogInfo("已暂存原版整章的决斗续接：" + originalName + "/" + node);
            }
            catch (Exception error)
            {
                throw new InvalidOperationException("原版整章的决斗续接无法在步骤 " + node
                    + " 暂存状态，已在进入战斗前停止：" + error.Message, error);
            }
        }

        internal DynValue Resume(Script script, ModPackage package, string story, LuaManager manager)
        {
            if (_restoring || manager == null || manager.ScriptName != _originalName
                || !IsCurrentSlot() || !GameplaySession.HasRecordedResult)
                throw new InvalidOperationException("原版整章的决斗续接缺少匹配的战斗结果或存档槽");
            DynValue state = new PortableState(script).Copy(_snapshot, "章节状态");
            string target = GameplaySession.PeekResume(package, story);
            if (string.IsNullOrEmpty(target))
                throw new InvalidOperationException("原版整章的决斗续接缺少返回步骤");
            _restoring = true;
            return DynValue.NewTuple(DynValue.NewString(target), state);
        }

        internal void Finish(ModPackage package, string story, string target, LuaManager manager)
        {
            if (!_restoring || GameplaySession.PeekResume(package, story) != target)
                throw new InvalidOperationException("原版整章的决斗续接步骤在恢复期间改变");
            if (manager == null || manager.ScriptName != _originalName || !IsCurrentSlot())
                throw new InvalidOperationException("原版整章的章节身份或存档槽在恢复期间改变");
            if (_scheduledName != _originalName)
                manager.SetCurrentStoryScript(_scheduledName);
            GameplaySession.ConsumeResume(package, story);
            LuaManagerPatch.Log?.LogInfo("已消费原版整章的决斗续接：" + _originalName + "/" + _node + " -> " + target);
        }

        internal static string CharacterKey(DynValue value)
        {
            if (value.Type != DataType.UserData || !(value.UserData.Object is StoryCharacterController character))
                throw new InvalidOperationException("当前说话人无法按原版人物编号重新绑定");
            var characters = LoadedCharacters();
            foreach (var entry in characters)
                if (ReferenceEquals(character, entry.Value)) return entry.Key;
            throw new InvalidOperationException("当前说话人没有可重新加载的原版人物编号");
        }

        internal static string DialogKey(DynValue bindings, DynValue argument)
        {
            if (bindings.Type == DataType.UserData && argument.Type == DataType.UserData)
            {
                object placeholder = bindings.UserData.Object;
                var properties = placeholder is SayDialogPlaceholder ? SayDialogs
                    : placeholder is MenuDialogPlaceholder ? MenuDialogs : Array.Empty<PropertyInfo>();
                foreach (PropertyInfo property in properties)
                    if (ReferenceEquals(property.GetValue(placeholder), argument.UserData.Object))
                        return property.Name;
            }
            throw new InvalidOperationException("原版整章的决斗续接无法重新绑定当前对话框，请在标准原版对话框的步骤插入决斗");
        }

        private static Dictionary<string, Character> LoadedCharacters()
        {
            return Characters?.GetValue(CharacterPlaceholder.Instance) as Dictionary<string, Character>
                ?? throw new InvalidOperationException("当前原版人物资源列表不可用");
        }

        private static void CaptureStage(Table snapshot, LuaManager manager)
        {
            var stage = Stage.GetActiveStage();
            if (stage == null || Portraits == null || OriginPortrait == null)
                throw new InvalidOperationException("找不到可续接的原版舞台或立绘数据");

            var visible = new HashSet<Character>(stage.CharactersOnStage.Where(character =>
                character != null && character.State != null && character.State.onScreen));
            var cast = new Table(snapshot.OwnerScript);
            var poses = new List<Character>();
            var characterKeys = new Dictionary<Character, string>();
            foreach (var entry in LoadedCharacters())
            {
                if (!(entry.Value is StoryCharacterController character) || character == null) continue;
                var portraits = Portraits.GetValue(character) as Dictionary<string, string>;
                if (portraits == null)
                    throw new InvalidOperationException("人物 " + entry.Key + " 的立绘资源列表不可用");
                var loaded = new Table(snapshot.OwnerScript);
                foreach (string portrait in portraits.Keys)
                    loaded.Append(DynValue.NewString(portrait));
                cast.Set(entry.Key, DynValue.NewTable(loaded));
                if (visible.Remove(character))
                {
                    if (character.State.holder == null || character.State.position == null)
                        throw new InvalidOperationException("人物 " + entry.Key + " 缺少可重建的舞台站位");
                    poses.Add(character);
                    characterKeys.Add(character, entry.Key);
                }
            }
            if (visible.Count != 0)
                throw new InvalidOperationException("舞台上存在无法按原版编号恢复的人物");
            var display = new Table(snapshot.OwnerScript);
            foreach (Character character in poses.OrderBy(person => person.State.holder.GetSiblingIndex()))
            {
                string portrait = OriginPortrait.GetValue(character) as string;
                if (string.IsNullOrEmpty(portrait))
                    throw new InvalidOperationException("人物 " + characterKeys[character] + " 的当前立绘没有原版键");
                var pose = new Table(snapshot.OwnerScript);
                pose.Set("id", DynValue.NewString(characterKeys[character]));
                pose.Set("portrait", DynValue.NewString(portrait));
                pose.Set("position", DynValue.NewString(character.State.position.name));
                pose.Set("facing", DynValue.NewString(character.State.facing.ToString().ToLowerInvariant()));
                display.Append(DynValue.NewTable(pose));
            }
            snapshot.Set("cast", DynValue.NewTable(cast));
            snapshot.Set("display", DynValue.NewTable(display));
            snapshot.Set("view", DynValue.NewString(CurrentView(manager)));
        }

        private static string CurrentView(LuaManager manager)
        {
            if (!string.IsNullOrEmpty(CustomImageRuntime.ActiveBackgroundReference))
                throw new InvalidOperationException("当前自定义背景无法按原版视图键恢复");
            var view = UnityEngine.Object.FindObjectsOfType<ViewFlowchartController>()
                .SingleOrDefault(controller => controller.gameObject.scene == manager.gameObject.scene);
            var image = ViewImage?.GetValue(view) as StoryViewImage;
            var renderer = ViewRenderer?.GetValue(image) as SpriteRenderer;
            if (renderer == null || Views == null)
                throw new InvalidOperationException("无法读取当前原版视图");
            if (!renderer.enabled || renderer.sprite == null || renderer.color.a == 0f) return "";
            if (Views.GetValue(image) is Dictionary<string, Sprite> sprites)
                foreach (var entry in sprites)
                    if (entry.Value == renderer.sprite) return entry.Key;
            throw new InvalidOperationException("当前背景没有可重建的原版视图键");
        }

        // Copy between interpreters without retaining a live Lua closure or a
        // Unity object from the unloaded Story. Preserve plain table aliases.
        private sealed class PortableState
        {
            private readonly Script _destination;
            private readonly Dictionary<Table, Table> _tables = new Dictionary<Table, Table>();
            private int _cells;
            private int _characters;

            internal PortableState(Script destination) { _destination = destination; }

            internal DynValue Copy(DynValue value, string path, int depth = 0)
            {
                if (++_cells > 8192 || depth > 32)
                    throw new InvalidOperationException("临时局部状态超过 8192 个值或 32 层表");
                switch (value.Type)
                {
                    case DataType.Nil:
                    case DataType.Void: return DynValue.Nil;
                    case DataType.Boolean: return DynValue.NewBoolean(value.Boolean);
                    case DataType.Number: return DynValue.NewNumber(value.Number);
                    case DataType.String:
                        if (value.String.Length > 262144 - _characters)
                            throw new InvalidOperationException("临时局部状态的文字超过 262144 字符");
                        _characters += value.String.Length;
                        return DynValue.NewString(value.String);
                    case DataType.Table:
                        if (value.Table.MetaTable != null)
                            throw new InvalidOperationException(path + " 含带元表的值");
                        if (_tables.TryGetValue(value.Table, out Table known)) return DynValue.NewTable(known);
                        var table = new Table(_destination);
                        _tables.Add(value.Table, table);
                        foreach (var pair in value.Table.Pairs)
                        {
                            var key = Copy(pair.Key, path, depth + 1);
                            string child = pair.Key.Type == DataType.String && pair.Key.String.Length <= 64
                                ? path + "/" + pair.Key.String : path;
                            table.Set(key, Copy(pair.Value, child, depth + 1));
                        }
                        return DynValue.NewTable(table);
                    default:
                        throw new InvalidOperationException(path + " 含无法跨场景重建的值（" + value.Type + "）");
                }
            }
        }
    }
}
