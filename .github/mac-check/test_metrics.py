"""Fast offline fixture checks, using the standard library only."""

import tempfile
import unittest
from pathlib import Path

from mac_client import Score, corpus


class EvaluationTests(unittest.TestCase):
    def test_counts_and_matching(self):
        rows = [["3", "three.wav", "It is ready.", "it is ready"]]
        metric = Score(rows)
        metric.add(
            ["3", "one.wav", "Ёлка, у дома!", "ёлка у дома"],
            "Елка дома",
            "It is ready.",
        )
        metric.add(["4", "two.wav", "Дом", "дом"], "", "")
        result = metric.summary()
        self.assertEqual((result["words"], result["word_errors"]), (4, 2))
        self.assertEqual((result["characters"], result["character_errors"]), (12, 4))
        self.assertEqual(
            (result["empty_transcripts"], result["empty_translations"]), (1, 1)
        )
        self.assertEqual(
            (result["paired"], result["prompts"], result["chrf2"]), (1, 1, 100.0)
        )

    def test_grams_are_clipped_in_each_sample(self):
        m = Score([["1", "", "AAAAAA"], ["2", "", "ABCDEF"]])
        m.add(["1", "", "", "one"], "one", "AAAAAAA")
        m.add(["2", "", "", "two"], "two", "X")
        self.assertEqual(m.order[0], [12, 8, 6])
        self.assertEqual(m.order[-1], [2, 2, 1])

    def test_files_remain_in_the_split(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            table = root / "rows.tsv"
            recording = root / "a.wav"
            recording.touch()
            (root / "alias.wav").symlink_to(recording)
            line = "1\ta.wav\tExample.\texample\n"
            table.write_text(line)
            self.assertEqual(corpus(root, 1)[0][1], "a.wav")
            for name in ("../a.wav", "/tmp/a.wav", "missing.wav", "alias.wav", "a.mp3"):
                table.write_text(line.replace("a.wav", name))
                with self.assertRaises(ValueError):
                    corpus(root, 1)
            for invalid in (
                "",
                line + line,
                line.replace("example", ""),
                "1\tmissing\n",
            ):
                table.write_text(invalid)
                with self.assertRaises(ValueError):
                    corpus(root, 1)


if __name__ == "__main__":
    unittest.main()
