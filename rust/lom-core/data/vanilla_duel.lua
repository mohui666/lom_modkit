-- A scene return creates a new interpreter. Transfer plain data and binding
-- keys so the chosen node resumes without rerunning original actions.
if not (mod_original_duel_suspend and mod_original_duel_resume and mod_original_duel_finish) then
    error("原版整章的决斗续接需要支持该功能的游戏接入组件，请从当前编辑器重新配置游戏环境")
end

local __lom_duel_untracked_step

local function __lom_dialog_key(bindings, args)
    if not args then return nil end
    if args.n == 1 then return mod_original_duel_dialog(bindings, args[1]) end
    error("原版整章的决斗续接无法重新绑定当前对话框，请在标准原版对话框的步骤插入决斗")
end

local function __lom_capture_duel()
    if __lom_duel_untracked_step then
        error("原版整章的决斗续接无法保存步骤 " .. __lom_duel_untracked_step
            .. " 写入的全局变量或场景对象。请把决斗移到这一步之前，或改用局部变量。")
    end
    local speaker, narrator, speaker_portrait
    if __lom_character then
        if __lom_character.n < 1 or __lom_character.n > 2
            or (__lom_character[2] ~= nil and type(__lom_character[2]) ~= "string") then
            error("原版整章的决斗续接无法重新绑定当前说话人的参数")
        end
        narrator = __lom_character[1] == narrative
        if not narrator then speaker = mod_original_duel_character(__lom_character[1]) end
        speaker_portrait = __lom_character[2]
    end
    return {
        locals = __lom_locals, flags = modflags, vars = modvars, speaker = speaker, narrator = narrator,
        options = __lom_options or sayoptions, speaker_portrait = speaker_portrait,
        dialog = __lom_dialog_key(saydialogs, __lom_dialog),
        menu = __lom_dialog_key(menudialogs, __lom_menu)
    }
end

local function __lom_restore_duel(state)
    __lom_locals = state.locals
    modflags, modvars = state.flags, state.vars
    if state.view ~= "" then
        runwait(flowcharts.LoadView(state.view))
        getvar(flowcharts.view, "ViewName").value = state.view
        runblock(flowcharts.view, "view")
    end
    for character, portraits in pairs(state.cast) do
        runwait(characters.LoadCharacterAsset(character))
        for _, portrait in ipairs(portraits) do characters.LoadCharacterPortrait(character, portrait) end
    end
    for _, pose in ipairs(state.display) do
        stage.show{character=characters.Get(pose.id), portrait=characters.GetPortrait(pose.id, pose.portrait),
            fromPosition=pose.position, toPosition=pose.position, facing=pose.facing,
            fadeDuration=0, moveDuration=0, useDefaultSettings=false}
    end
    if state.dialog then setsaydialog(saydialogs[state.dialog]) end
    if state.menu then setmenudialog(menudialogs[state.menu]) end
    if state.narrator then
        setcharacter(narrative)
    elseif state.speaker then
        if state.speaker_portrait then
            setcharacter(characters.Get(state.speaker), state.speaker_portrait)
        else
            setcharacter(characters.Get(state.speaker))
        end
    end
    for key in pairs(sayoptions) do sayoptions[key] = nil end
    for key, value in pairs(state.options) do sayoptions[key] = value end
end
