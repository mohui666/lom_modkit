using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using HarmonyLib;
using Mortal.Combat;
using Mortal.Core;
using OBB.Framework.Data;
using UnityEngine;
using UnityEngine.AddressableAssets;
using UnityEngine.ResourceManagement.AsyncOperations;
using UnityEngine.UI;
using UnityObject = UnityEngine.Object;

namespace MortalModHost
{
    internal static class CombatGuestDialogue
    {
        private static readonly FieldInfo NativeDialogues = AccessTools.Field(typeof(CombatEventActionDialog), "_dialogs");
        private static readonly FieldInfo NativeSpeaker = AccessTools.Field(typeof(CombatDialogItem), "_character");
        private static readonly FieldInfo NativeCharacter = AccessTools.Field(typeof(CombatDialogItem), "_characterKey");
        private static readonly FieldInfo NativeImage = AccessTools.Field(typeof(CombatDialogItem), "_characterImage");
        private static Dictionary<string, object> _characters;
        private static Dictionary<string, Sprite> _combatPortraits;
        private static AsyncOperationHandle<Sprite> _portraitHandle;
        private static Texture2D _texture;
        private static Sprite _userPortrait;

        internal static IEnumerator Say(CombatManager manager, CombatRoundScript.Line line)
        {
            string character = line.Character;
            string name;
            Sprite portrait = null;
            try
            {
                if (ContentRef.IsUserRef(character))
                {
                    UserContent content = CustomGameplayRuntime.ResolveContent(
                        CustomGameplayRuntime.CurrentPackage(), character);
                    if (content.Type != "character")
                        throw new InvalidOperationException("决斗对白人物类型错误：" + character);
                    name = content.Name;
                    _texture = new Texture2D(2, 2, TextureFormat.RGBA32, false);
                    if (GifImageRuntime.Load(_texture, content.Bytes, true))
                    {
                        _userPortrait = Sprite.Create(_texture, new Rect(0, 0, _texture.width, _texture.height),
                            new Vector2(0.5f, 0.5f), 100);
                        portrait = _userPortrait;
                    }
                    else LuaManagerPatch.Log?.LogWarning("决斗对白人物立绘读取失败：" + character);
                }
                else
                {
                    string key = "Character/" + character;
                    name = LocalizationManager.Instance.LocaleResolver.GetString(key);
                    if (string.IsNullOrEmpty(name) || name == key) name = character;
                    if (_combatPortraits == null)
                        _combatPortraits = ReadCombatPortraits();
                    _combatPortraits.TryGetValue(character, out portrait);
                    string address = portrait == null ? PortraitAddress(character) : null;
                    if (!string.IsNullOrEmpty(address))
                    {
                        _portraitHandle = Addressables.LoadAssetAsync<Sprite>(address);
                        if (!_portraitHandle.IsDone) yield return _portraitHandle;
                        if (_portraitHandle.Status == AsyncOperationStatus.Succeeded)
                            portrait = _portraitHandle.Result;
                        else LuaManagerPatch.Log?.LogWarning("决斗对白人物立绘读取失败：" + character);
                    }
                }

                bool friend = line.Speaker == "player_guest";
                IEnumerator dialogue = friend ? manager.FriendSay(character, line.Text, portrait)
                                              : manager.EnemySay(character, line.Text, portrait);
                if (!dialogue.MoveNext()) yield break;
                var panel = Traverse.Create(manager).Field(friend ? "_friendDialog" : "_enemyDialog")
                    .GetValue<CombatDialogUI>();
                var fields = Traverse.Create(panel);
                fields.Field("_nameText").GetValue<Text>().text = name;
                Image icon = fields.Field("_iconImage").GetValue<Image>();
                bool enabled = icon.enabled;
                bool preserveAspect = icon.preserveAspect;
                icon.enabled = portrait != null;
                icon.preserveAspect = true;
                try
                {
                    do { yield return dialogue.Current; } while (dialogue.MoveNext());
                }
                finally
                {
                    if (icon != null)
                    {
                        icon.enabled = enabled;
                        icon.preserveAspect = preserveAspect;
                    }
                }
            }
            finally { ReleaseLineAssets(); }
        }

        private static Dictionary<string, Sprite> ReadCombatPortraits()
        {
            var portraits = new Dictionary<string, Sprite>(StringComparer.Ordinal);
            if (NativeDialogues == null || NativeSpeaker == null || NativeCharacter == null || NativeImage == null)
                return portraits;

            foreach (var action in Resources.FindObjectsOfTypeAll<CombatEventActionDialog>())
            {
                if (!(NativeDialogues.GetValue(action) is List<CombatDialogItem> lines)) continue;
                foreach (var line in lines)
                {
                    if (line == null) continue;
                    var speaker = (CombatDialogCharacterType)NativeSpeaker.GetValue(line);
                    if (speaker != CombatDialogCharacterType.我方第三者 && speaker != CombatDialogCharacterType.敵方第三者)
                        continue;
                    var character = NativeCharacter.GetValue(line) as StoryMappingItem;
                    var sprite = NativeImage.GetValue(line) as Sprite;
                    if (character == null || string.IsNullOrEmpty(character.Value) || sprite == null) continue;
                    // Distinct native images may be specific to an event. In
                    // this case retain the default portrait for authored lines.
                    if (!portraits.TryGetValue(character.Value, out Sprite previous))
                        portraits.Add(character.Value, sprite);
                    else if (previous != sprite)
                        portraits[character.Value] = null;
                }
            }
            return portraits;
        }

        private static string PortraitAddress(string character)
        {
            if (_characters == null)
            {
                using (Stream stream = typeof(CombatGuestDialogue).Assembly
                    .GetManifestResourceStream("MortalModHost.character_map.json"))
                using (var reader = new StreamReader(stream))
                    _characters = (Dictionary<string, object>)MiniJson.Parse(reader.ReadToEnd());
            }
            if (!_characters.TryGetValue(character, out object raw) || !(raw is Dictionary<string, object> entry))
                return null;
            if (entry.TryGetValue("portraits", out object value) && value is Dictionary<string, object> portraits
                && portraits.TryGetValue("normal", out object normal))
                return normal as string;
            return entry.TryGetValue("first", out object first) ? first as string : null;
        }

        internal static void Clear()
        {
            _combatPortraits = null;
            ReleaseLineAssets();
        }

        private static void ReleaseLineAssets()
        {
            if (_portraitHandle.IsValid()) Addressables.Release(_portraitHandle);
            _portraitHandle = default;
            if (_userPortrait != null) UnityObject.Destroy(_userPortrait);
            if (_texture != null) UnityObject.Destroy(_texture);
            _userPortrait = null;
            _texture = null;
        }
    }
}
