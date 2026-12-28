//! The human's answers to what a harness asked, held against its questions: only what they offer is
//! picked, and each is answered, so no agent is told of an answer the human didn't give.

use bazhen_harness::Given;
use bazhen_protocol::mail::{AskedQuestion, QuestionAnswer, ReplyAttentionRequest};
use bazhen_protocol::text::MESSAGE_BODY_MAX_CHARS;

/// What `req` answers each of `asks` with, or why it can't be taken. One that doesn't take its
/// answer apart is the answer to a single question, in the human's own words.
pub(super) fn given(
    asks: &[AskedQuestion],
    req: &ReplyAttentionRequest,
) -> Result<Vec<Given>, String> {
    if req.answers.is_empty() {
        let own = QuestionAnswer {
            picks: Vec::new(),
            words: Some(req.body.clone()),
        };
        return each(asks, &[own]);
    }
    each(asks, &req.answers)
}

fn each(asks: &[AskedQuestion], answers: &[QuestionAnswer]) -> Result<Vec<Given>, String> {
    if asks.len() != answers.len() {
        return Err(format!(
            "it asks {} at once, and each takes an answer of its own: {} came",
            asks.len(),
            answers.len()
        ));
    }
    let texts = answers
        .iter()
        .flat_map(|answer| answer.picks.iter().chain(&answer.words));
    if texts.map(|text| text.chars().count()).sum::<usize>() > MESSAGE_BODY_MAX_CHARS {
        return Err(format!(
            "the answers are over the {MESSAGE_BODY_MAX_CHARS} characters they may be together"
        ));
    }
    asks.iter().zip(answers).map(one).collect()
}

fn one((ask, answer): (&AskedQuestion, &QuestionAnswer)) -> Result<Given, String> {
    let place = |pick: &String| {
        let at = ask.options.iter().position(|option| &option.label == pick);
        at.ok_or_else(|| "what was picked isn't one of the answers it offers".to_owned())
    };
    let mut picks = answer
        .picks
        .iter()
        .map(place)
        .collect::<Result<Vec<_>, _>>()?;
    picks.sort_unstable();
    picks.dedup();
    if picks.len() > 1 && !ask.many {
        return Err("only one answer may be picked".to_owned());
    }
    let words = answer.words.clone().unwrap_or_default();
    let is_blank = words.trim().is_empty();
    if ask.picks_only && !is_blank {
        return Err("only what it offers answers it, and no other words".to_owned());
    }
    if picks.is_empty() && is_blank {
        return Err("each question takes an answer: one has none".to_owned());
    }
    Ok(Given {
        picks,
        words: if is_blank { String::new() } else { words },
    })
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::mail::AnswerOption;

    use super::*;

    fn ask(options: &[&str], many: bool, picks_only: bool) -> AskedQuestion {
        let option = |label: &&str| AnswerOption {
            label: (*label).to_owned(),
            why: None,
            recommended: false,
        };
        AskedQuestion {
            question: None,
            options: options.iter().map(option).collect(),
            many,
            picks_only,
        }
    }

    fn answer(picks: &[&str], words: Option<&str>) -> QuestionAnswer {
        QuestionAnswer {
            picks: picks.iter().map(|pick| (*pick).to_owned()).collect(),
            words: words.map(str::to_owned),
        }
    }

    fn told(asks: &[AskedQuestion], answers: &[QuestionAnswer]) -> Result<Vec<Given>, String> {
        let req = ReplyAttentionRequest {
            idempotency_key: "k".to_owned(),
            body: "the whole answer".to_owned(),
            answers: answers.to_vec(),
        };
        given(asks, &req)
    }

    fn of(picks: &[usize], words: &str) -> Given {
        Given {
            picks: picks.to_vec(),
            words: words.to_owned(),
        }
    }

    #[test]
    fn takes_picks_by_their_places_with_the_humans_words_and_a_lone_text_as_words() {
        let asks = [
            ask(&["A", "B"], false, false),
            ask(&["A", "B", "C"], true, true),
            ask(&[], false, false),
        ];
        let answers = [
            answer(&["B"], Some("but later")),
            answer(&["C", "A", "C"], Some(" \n")),
            answer(&[], Some("Ada")),
        ];
        assert_eq!(
            told(&asks, &answers),
            Ok(vec![of(&[1], "but later"), of(&[0, 2], ""), of(&[], "Ada")])
        );
        assert_eq!(told(&asks[..1], &[]), Ok(vec![of(&[], "the whole answer")]));
    }

    #[test]
    fn refuses_what_a_question_doesnt_offer_and_one_left_without_an_answer() {
        let one = [ask(&["A", "B"], false, false)];
        let only = [ask(&["A", "B"], false, true)];
        let half = "x".repeat(MESSAGE_BODY_MAX_CHARS);
        let refused = [
            (&one, vec![answer(&["C"], None)], "isn't one of the answers"),
            (&one, vec![answer(&["A", "B"], None)], "only one answer"),
            (&one, vec![answer(&[], Some(" \n"))], "one has none"),
            (&one, vec![answer(&["A"], None); 2], "it asks 1 at once"),
            (&one, vec![answer(&["A"], Some(&half))], "characters"),
            (&only, vec![answer(&["A"], Some("b"))], "no other words"),
            (&only, vec![], "no other words"),
        ];
        for (asks, answers, why) in refused {
            let said = told(asks, &answers).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        let two = [one[0].clone(), one[0].clone()];
        assert!(told(&two, &[]).unwrap_err().contains("it asks 2 at once"));
    }
}
