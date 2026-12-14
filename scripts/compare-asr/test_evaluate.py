"""Checks for the evaluation itself. No speech models or audio devices needed."""
import unittest
from unittest.mock import patch

from corpus import PASSES, ROOT
from evaluate import score_speakers
from models import fetch


class EvaluationTests(unittest.TestCase):
    def test_command_inputs_still_come_from_the_app_corpus(self):
        tests = (ROOT / "src-tauri/src/audio_toolkit/text_passes/tests.rs").read_text()
        self.assertEqual(len(PASSES), 16)
        for _, text in PASSES:
            self.assertIn(text, tests)

    def evaluate(self, pieces):
        call = {
            "turns": [(0, "One!"), (1, "Two, three.")],
            "segments": [{"spk": "z", "s": 0, "e": 1}, {"spk": "a", "s": 2, "e": 4}],
            "pieces": [("first", 0), ("second", 2)],
        }

        def request(path, meeting):
            self.assertTrue(meeting)
            return {"words": [dict(w=text, s=start, e=start + 0.1)
                              for text, start in pieces[path]]}

        return score_speakers(call, request)

    def test_speaker_keys_are_arbitrary_and_times_restart_on_each_piece(self):
        result = self.evaluate({"first": [("One", 0)], "second": [("two", 0), ("three", 1)]})
        self.assertEqual(result, (3, 0, 0))

    def test_incorrect_voice_counts_even_with_perfect_text(self):
        result = self.evaluate({"first": [("One", 0), ("two", 0.5)], "second": [("three", 1)]})
        self.assertEqual(result, (3, 0, 1))

    def test_missing_word_is_not_a_speaker_error(self):
        result = self.evaluate({"first": [("one", 0)], "second": [("three", 1)]})
        self.assertEqual(result, (3, 1, 1))

    def test_missing_timings_fail_the_run(self):
        with self.assertRaisesRegex(ValueError, "No times"):
            self.evaluate({"first": []})

    def test_download_rejects_another_revision(self):
        with patch("models.subprocess.check_output", return_value=b'{"sha":"unrelated"}'):
            with self.assertRaisesRegex(ValueError, "revision"):
                fetch(ROOT, "coreml", "nano")


if __name__ == "__main__":
    unittest.main()
