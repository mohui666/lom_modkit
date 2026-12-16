using System.Collections;
using System.Collections.Generic;
using Mortal.Combat;
using UnityEngine;

namespace MortalModHost
{
    // This class is instantiated only for a package-owned CombatStateEffectScriptable.
    public sealed class CustomSupportEffectUnit : CombatStateEffectUnitScriptable
    {
        internal CustomGameplayDefinition Definition;
        private int _remaining, _lastRound = -1;
        private bool _casting;
        private readonly Dictionary<string, CombatStatItem> _modifiers = new Dictionary<string, CombatStatItem>();

        // Only the parent enters CombatActionController.AddEffect. Each
        // embedded support keeps its own units, trigger checks and counters.
        private readonly List<CombatStateEffect> _children = new List<CombatStateEffect>();

        internal void BindUI(CombatStateEffectUI ui)
        {
            foreach (var child in _children) child.SetUI(ui);
        }

        private IEnumerator Forward(System.Func<CombatStateEffect, IEnumerator> invoke)
        {
            for (int i = 0; i < _children.Count; i++)
            {
                var child = _children[i];
                if (!child.IsRemove)
                {
                    var action = invoke(child);
                    if (action != null) yield return action;
                }
                if (child.IsRemove)
                {
                    _children.RemoveAt(i--);
                    yield return child.Remove();
                }
            }
        }

        private static CombatStatItem Stat(CombatStatController actor, string key)
        {
            switch (key)
            {
                case "dodge": return actor.DodgeAddition;
                case "hit": return actor.HitValue;
                case "defence": return actor.Defence;
                case "strength": return actor.Strength;
                case "dexterity": return actor.Dexterity;
                case "sword": return actor.Sword;
                case "fist": return actor.Fist;
                case "martial_weapon": return actor.MartialWeapon;
                case "talking": return actor.Talking;
                case "damage": return actor.AttackDamageAddition;
                case "absorb": return actor.DamageAbsorbAddition;
                case "weapon_hit": return actor.WeaponHitValue;
                case "melee_damage": return actor.MeleeAttackDamageAddition;
                case "ultimate_damage": return actor.UltimateAttackDamageAddition;
                case "weapon_damage": return actor.WeaponDamageAddition;
                case "talk_damage": return actor.TalkDamageAddition;
                case "fate": return actor.Fate;
                default: throw new System.InvalidOperationException("未知援助属性：" + key);
            }
        }

        internal void ReleaseModifiers()
        {
            foreach (var pair in _modifiers) pair.Value.RemoveModify(pair.Key);
            _modifiers.Clear();
        }

        public override IEnumerator Remove(CombatStateEffectParameter param)
        {
            ReleaseModifiers();
            foreach (var child in _children) yield return child.Remove();
            _children.Clear();
        }

        public override IEnumerator Init(CombatStateEffectParameter param)
        {
            ReleaseModifiers();
            _remaining = Definition.Uses == 0 ? -1 : Definition.Uses;
            bool active = false;
            for (int i = 0; i < Definition.Effects.Count; i++)
            {
                var action = Definition.Effects[i];
                if (action.Type == "support")
                {
                    var template = CustomGameplayRuntime.SupportTemplate(param.CombatManager.EffectDatabase, action.Key);
                    var copy = CustomGameplayRuntime.CloneState(template);
                    // Distinct keys prevent one modifier cancelling another
                    // when two merged templates award the same attribute.
                    CustomGameplayRuntime.Set(copy, "_key", param.Effect.Key + ":support:" + i);
                    var child = copy.Init(param.Source.gameObject);
                    if (child.InitCheck())
                    {
                        _children.Add(child);
                        yield return child.Init();
                    }
                    continue;
                }
                if (action.Type != "stat") { active = true; continue; }
                var actor = action.Target == "self" ? param.Source : param.Target;
                var stat = Stat(actor.Stat, action.Key);
                string key = param.Effect.Key + ":" + GetInstanceID() + ":" + i;
                stat.AddModify(key, action.Value);
                _modifiers.Add(key, stat);
            }
            if (!active) _remaining = 0;
            param.Effect.DisplayCount = active ? _remaining : -1;
            yield break;
        }
        public override IEnumerator ApplyBeforeAction(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyBeforeAction());
            if (Definition.Trigger != "round_start" || param.CombatManager.CurrentRounds == _lastRound) yield break;
            _lastRound = param.CombatManager.CurrentRounds;
            yield return Cast(param);
        }
        public override IEnumerator ApplyAfterAction(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyAfterAction());
            if (Definition.Trigger == "after_action") yield return Cast(param);
        }
        public override bool CheckTriggerAfterAttacked(CombatStateEffectParameter param)
        {
            return !_casting && (_children.Count != 0 || Definition.Trigger == "after_hit" && _remaining != 0);
        }
        public override IEnumerator TriggerAfterAttacked(CombatStateEffectParameter param)
        {
            if (_children.Count > 0)
                yield return Forward(child => child.CheckTriggerAfterAttacked() ? child.TriggerAfterAttacked() : null);
            if (Definition.Trigger == "after_hit") yield return Cast(param);
        }
        public override IEnumerator ApplyInitAction(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyInitAction());
        }

        public override IEnumerator ApplyBeforeResult(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyBeforeResult());
        }

        public override IEnumerator ApplyAfterResult(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyAfterResult());
        }

        public override IEnumerator ApplyRoundEnd(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.ApplyRoundEnd());
        }

        public override IEnumerator TriggerDuringAttack(CombatStateEffectParameter param)
        {
            if (_children.Count > 0) yield return Forward(child => child.TriggerDuringAttack());
        }

        public override IEnumerator OnStateEffectRemoved(CombatStateEffectParameter param, CombatActionController removedOwner, string removedKey)
        {
            if (_children.Count > 0) yield return Forward(child => child.OnStateEffectRemoved(removedOwner, removedKey));
        }

        private IEnumerator Cast(CombatStateEffectParameter param)
        {
            if (_remaining == 0 || _casting || param.Source == null || param.Source.IsDead) yield break;
            int round = param.CombatManager.CurrentRounds;
            float selfHp = param.Source.Stat.CurrentHealthPct;
            float enemyHp = param.Target != null ? param.Target.Stat.CurrentHealthPct : float.NaN;
            var selected = Definition.SelectActions(round, selfHp, enemyHp, () => Random.Range(0, 100));
            if (selected.Count == 0) yield break;
            _casting = true;
            try
            {
                if (_remaining > 0) _remaining--;
                param.Effect.DisplayCount = _remaining;
                if (param.Effect.UI != null) yield return param.Effect.UI.Cast();
                foreach (CustomSupportAction action in selected)
                {
                    CombatActionController target = action.Target == "self" ? param.Source : param.Target;
                    if (target == null || target.IsDead) continue;
                    if (action.Type == "effect") yield return CustomGameplayRuntime.ApplySupportState(target, action.Key);
                    else if (action.Type == "stamina") yield return target.ModifyStamina(action.Value);
                    else yield return target.ModifyHealth(action.Type == "damage" ? -action.Value : action.Value);
                }
                if (param.Effect.UI != null)
                {
                    yield return param.Effect.UI.CastFinish();
                    param.Effect.UI.UpdateEffect();
                }
                if (_remaining == 0 && _modifiers.Count == 0 && _children.Count == 0)
                {
                    param.Effect.SetDisable(true);
                    param.Effect.SetRemove(true);
                }
            }
            finally { _casting = false; }
        }
    }
}
