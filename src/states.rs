use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuizSession {
    pub answer: String,
    pub kind: String,
    pub correct: bool,
}
