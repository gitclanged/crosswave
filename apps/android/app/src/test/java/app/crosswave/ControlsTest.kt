package app.crosswave

import org.junit.Assert.*
import org.junit.Test

class ControlsTest {
    private val controls = Controls.parse(
        "mode\tSky\tMode\tPick\t\t\ta\tb\tchoice\ta\tAuto\tb\tMine\n" +
        "tint\tSky\tTint\tRGB\tmode\tb\t#102030\t#ffffff\tcolour\n" +
        "rate\tFlow\tRate\tSpeed\t\t\t1\t2\tslider\t0.1\t4\t0.05\n" +
        "visible\tFlow\tOn\tEnable\t\t\ttrue\tfalse\ttoggle\n"
    )

    @Test fun changingModeRevealsDependentEditors() {
        assertEquals(listOf("Sky", "Flow"), controls.groups)
        assertEquals(2, controls.page("Sky").size)
        assertEquals(1, controls.edit("mode", "a").page("Sky").size)
    }

    @Test fun resetIncludesHiddenFieldsAndRespectsPages() {
        val reset = controls.edit("mode", "a").reset("Sky")
        assertTrue(reset.text.contains("tint = #102030"))
        assertTrue(reset.text.contains("visible = false"))
        assertTrue(reset.reset(null).fields.all { it.value == it.initial })
    }

    @Test fun sliderUsesDecimalTicksAndBounds() {
        val slider = controls.page("Flow").first()
        assertEquals("1.3", slider.snap(1.3000001f))
        assertEquals("1.35", slider.snap(1.325f))
        assertEquals("4", slider.snap(4.2f))
        assertEquals("0.1", slider.snap(-1f))
    }

    @Test fun newGroupsCanIncludeMultilineHelpAndCrossPageConditions() {
        val extra = "new\tSound\tGain\t50%25%09wide%0D%0A%2509\tvisible\ttrue\t-0.5\t1\tslider\t-1\t1\t0.01"
        val model = Controls(controls.fields + Controls.parse(extra).fields)
        assertTrue(model.page("Sound").isEmpty())
        val enabled = model.edit("visible", "true")
        val gain = enabled.page("Sound").single()
        assertEquals("50%\twide\r\n%09", gain.help)
        assertEquals("-0.5", enabled.edit(gain.key, gain.initial).page("Sound").single().value)
    }

    @Test fun severalValuesMayRevealASettingButNotBehindAClosedSwitch() {
        val music = Controls.parse(
            "on\tMusic\tOn\tHelp\t\t\tfalse\ttrue\ttoggle\n" +
            "mode\tMusic\tMode\tHelp\ton\ttrue\tauto\tmanual\tchoice\tauto\tAuto\tmanual\tMine\tclub\tClub\n" +
            "ripples\tMusic\tRipples\tHelp\tmode\tauto|manual\t1\t1\tslider\t0\t2\t0.5\n" +
            "form\tMusic\tForm\tHelp\tmode\tmanual\t1\t1\tslider\t0\t2\t0.5\n"
        )
        fun shown(controls: Controls) = controls.page("Music").map { it.key }
        assertEquals(listOf("on", "mode", "ripples", "form"), shown(music))
        assertEquals(listOf("on", "mode", "ripples"), shown(music.edit("mode", "auto")))
        assertEquals(listOf("on", "mode"), shown(music.edit("mode", "club")))
        assertEquals(listOf("on"), shown(music.edit("on", "false")))
        assertEquals("manual", music["mode"])
        assertNull(music["nothing"])
    }

    @Test fun ownPresetsAreReadFromTheNativeAnswer() {
        val presets = Presets.parse("[50%25]%0Amusic = 1\na = 1%0A\n\ntrue\nfalse\n50%25\nClub\n")
        assertEquals("[50%]\nmusic = 1", presets.file)
        assertEquals("a = 1\n", presets.settings)
        assertEquals("", presets.current)
        assertTrue(presets.hasOwn && !presets.builtIn)
        assertEquals(listOf("50%", "Club"), presets.names)
        assertTrue(presets.taken(" club ") && !presets.taken("disco"))
        assertTrue(Presets.parse("f\ns\n\nfalse\ntrue\n").names.isEmpty())
    }

    @Test fun onlyTheThreePhoneBrandsReceiveTips() {
        for (brand in listOf("OnePlus", "OPPO", "realme", "ReAlMe")) assertTrue(showPhoneTips(brand))
        for (brand in listOf("Google", "OnePlus Labs", "")) assertFalse(showPhoneTips(brand))
    }
}
