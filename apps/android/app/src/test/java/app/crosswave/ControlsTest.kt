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
        assertTrue(presets.taken("club") && !presets.taken("disco"))
        assertTrue(Presets.parse("f\ns\n\nfalse\ntrue\n").names.isEmpty())
    }

    private val picture = Controls.parse(
        "time_of_day\tColors\tTime\tHelp\t\t\tauto\tauto\tchoice\tauto\tClock\tday\tDay\tnight\tNight\n" +
        "color_top\tColors\tTop\tHelp\t\t\t#000001\t#000001\tcolour\n" +
        "color_bottom\tColors\tBottom\tHelp\t\t\t#000002\t#000002\tcolour\n" +
        "color_night\tColors\tNight\tHelp\t\t\tfalse\ttrue\ttoggle\n" +
        "color_night_top\tColors\tTop\tHelp\t\t\t#000003\t#000003\tcolour\n" +
        "color_night_bottom\tColors\tBottom\tHelp\t\t\t#000004\t#000004\tcolour\n" +
        "hue_shift\tColors\tHue\tHelp\t\t\t0\t40\tslider\t-180\t180\t1\n" +
        "saturation\tColors\tSaturation\tHelp\t\t\t1\t1\tslider\t0\t2\t0.05\n" +
        "wave_color\tWave\tColor\tHelp\t\t\t#ffffff\t#ffffff\tcolour\n" +
        "music_enabled\tMusic\tMusic\tHelp\t\t\tfalse\ttrue\ttoggle\n" +
        "music_color_source\tMusic\tSource\tHelp\t\t\tmusic\tmusic\tchoice\tmusic\tMusic\town\tMine\n"
    )

    @Test fun thePreviewShowsTheColourThatIsPicked() {
        /** What the preview changes. A later line counts. */
        fun changes(key: String, model: Controls = picture): List<String> {
            val text = model.preview(key)
            assertTrue(text.startsWith(model.text + "\n"))
            return text.removePrefix(model.text + "\n").lines()
        }
        assertEquals(picture.text, picture.preview(null))
        assertEquals(listOf("music_enabled = false"), changes("wave_color"))
        assertEquals(listOf("music_enabled = false", "time_of_day = day"), changes("color_top"))
        assertEquals(listOf("music_enabled = false"), changes("color_top", picture.edit("color_night", "false")))
        assertEquals(listOf("music_enabled = false"), changes("color_top", picture.edit("time_of_day", "night")))
        // At a fixed time these two never show on the wallpaper, so nobody can pick them.
        fun offered(model: Controls) = model.page("Colors").map { it.key }.filter { it.startsWith("color_night") }
        assertEquals(listOf("color_night", "color_night_top", "color_night_bottom"), offered(picture))
        for (time in listOf("day", "night")) assertEquals(listOf("color_night"), offered(picture.edit("time_of_day", time)))
        assertEquals(listOf("music_enabled = false", "time_of_day = night", "color_top = #000003", "color_bottom = #000004"),
            changes("color_night_bottom"))
    }

    @Test fun thePickerNamesWhatChangesItsColours() {
        val tints = picture.tints("color_top")
        assertEquals(listOf("hue_shift"), tints.map { it.key })
        assertTrue(picture.tints("wave_color").isEmpty())
        val normal = picture.reset(tints)
        assertTrue(normal.tints("color_top").isEmpty())
        assertEquals("nothing else changes", picture.edit("hue_shift", "0").text, normal.text)
    }

    @Test fun musicMayTakeTheColoursUnlessOneKeepsThem() {
        assertTrue(picture.musicColours)
        assertFalse(picture.edit("music_color_source", "own").musicColours)
        assertFalse(picture.edit("music_enabled", "false").musicColours)
        val loud = Controls(picture.fields + Controls.parse(
            "music_mode\tMusic\tMode\tHelp\t\t\tauto\tmanual\tchoice\tauto\tAuto\tsilk\tSilk\tmanual\tMine\n" +
            "music_strength\tMusic\tStrength\tHelp\t\t\t1\t1\tslider\t0\t2\t0.05\n" +
            "music_colors\tMusic\tColors\tHelp\t\t\t1\t1\tslider\t0\t2\t0.05\n"
        ).fields)
        assertTrue(loud.musicColours)
        assertFalse(loud.edit("music_strength", "0").musicColours)
        val plain = loud.edit("music_colors", "0")
        assertFalse(plain.musicColours)
        // A preset brings its own, and Auto still shifts the hue.
        assertTrue(plain.edit("music_mode", "silk").musicColours && plain.edit("music_mode", "auto").musicColours)
        assertTrue(picture.picksColours("Colors") && !picture.picksColours("Music"))
    }

    @Test fun aStrongPresetLeavesItsStrengthBehindOnlyIfSomebodyWantsIt() {
        fun strength(value: String) = Controls.parse("music_strength\tMusic\tStrength\tHelp\t\t\t1\t$value\tslider\t0\t2\t0.05")
        val raised = Raised()
        fun left(value: String) = raised.left(strength(value))["music_strength"]
        assertEquals("1.25", left("1.25"))
        raised.adopted(strength("1"), strength("1.25"))
        assertEquals("1", left("1.25"))
        // Only once. From now on this is the user's own choice.
        assertEquals("1.25", left("1.25"))
        raised.adopted(strength("1"), strength("2"))
        assertEquals("0.5", left("0.5"))
        assertEquals("2", left("2"))
        raised.adopted(strength("1"), strength("1"))
        assertEquals("1", left("1"))
    }

    @Test fun theFrameLimitIsOneChoice() {
        val model = Controls.parse("limit_frame_rate\tPower\tLimit\tHelp\t\t\tfalse\tfalse\ttoggle\n" +
            "frame_rate\tPower\tRate\tHelp\tlimit_frame_rate\ttrue\t60\t60\tslider\t1\t1000\t1\n")
        fun shown(model: Controls) = model.page("Power").single()
        assertEquals("0", shown(model).value)
        assertEquals(listOf("0", "30", "60", "90", "120"), shown(model).args.chunked(2) { it[0] })
        val limited = model.edit("limit_frame_rate", "90")
        assertEquals("limit_frame_rate = true\nframe_rate = 90", limited.text)
        assertEquals("90", shown(limited).value)
        // From a file that somebody has changed, or from an older version.
        val odd = shown(limited.edit("frame_rate", "72"))
        assertEquals("72", odd.value)
        assertEquals(listOf("0", "30", "60", "72", "90", "120"), odd.args.chunked(2) { it[0] })
        assertEquals("limit_frame_rate = false\nframe_rate = 90", limited.edit("limit_frame_rate", "0").text)
    }

    @Test fun namesAreShortenedBetweenCharacters() {
        val face = "\uD83D\uDE00"
        assertEquals("a".repeat(40), Presets.shorten("a".repeat(41)))
        assertEquals(face.repeat(40), Presets.shorten(face.repeat(41)))
        assertEquals("Club", Presets.shorten("Club"))
    }

    @Test fun onlyTheThreePhoneBrandsReceiveTips() {
        for (brand in listOf("OnePlus", "OPPO", "realme", "ReAlMe")) assertTrue(showPhoneTips(brand))
        for (brand in listOf("Google", "OnePlus Labs", "")) assertFalse(showPhoneTips(brand))
    }
}
