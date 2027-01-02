package app.crosswave

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

class KeeperTest {
    @get:Rule val folder = TemporaryFolder()

    private fun wait(what: String, done: () -> Boolean) {
        val end = System.nanoTime() + 10_000_000_000
        while (!done()) {
            assertTrue(what, System.nanoTime() < end)
            Thread.sleep(5)
        }
    }

    @Test fun aNewScreenReadsWhatWasHandedOverLastAndTheFileGetsItToo() {
        val written = CopyOnWriteArrayList<String>()
        val keeper = Keeper({ folder.root }) { name, text -> written += name; "$text!" }
        for (i in 0..500) {
            keeper.write("settings.ini", "$i")
            keeper.write("presets.ini", "p$i")
            assertEquals("$i", keeper.read("settings.ini"))
        }
        wait("the last texts") {
            folder.root.readStored("settings.ini") == "500!" && folder.root.readStored("presets.ini") == "p500!"
        }
        assertTrue("$written", written.size < 100)
        assertEquals(setOf("settings.ini", "presets.ini"), folder.root.list()!!.toSet())
    }

    @Test fun whatCannotBeReadIsNotEmpty() {
        assertEquals("", folder.root.readStored("settings.ini"))
        folder.newFile("settings.ini").writeText("a = 1")
        assertEquals("a = 1", folder.root.readStored("settings.ini"))
        folder.newFolder("presets.ini").resolve("x").writeText("")
        assertNull(folder.root.readStored("presets.ini"))
        folder.newFile("long").writeBytes(ByteArray(LONGEST_TEXT + 1))
        assertNull(folder.root.readStored("long"))
    }

    @Test fun aFailureIsToldAndTheNextTextIsTriedAgain() {
        var place = File(folder.root, "missing")
        val keeper = Keeper({ place }) { _, text -> text }
        keeper.write("settings.ini", "1")
        wait("the failure") { keeper.failures.tryReceive().getOrNull() == "settings.ini" }
        place = folder.root
        keeper.write("settings.ini", "2")
        wait("the second text") { folder.root.readStored("settings.ini") == "2" }
    }

    @Test fun aNewScreenDoesNotReadWhatCouldNotBeWritten() {
        folder.newFile("settings.ini").writeText("old")
        // A folder in the place of the new file makes the last step fail.
        var fails = true
        val keeper = Keeper({ folder.root }) { _, text -> if (fails) error("no space") else text }
        keeper.write("settings.ini", "new")
        wait("the failure") { keeper.failures.tryReceive().getOrNull() == "settings.ini" }
        assertEquals("old", keeper.read("settings.ini"))
        assertEquals(listOf("settings.ini"), folder.root.list()!!.toList())
        fails = false
        keeper.write("settings.ini", "newer")
        wait("the next text") { folder.root.readStored("settings.ini") == "newer" }
        assertEquals("newer", keeper.read("settings.ini"))
    }
}
