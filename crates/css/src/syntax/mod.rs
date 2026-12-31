//! Sintaxis de CSS: del texto a los tokens y de los tokens a declaraciones y reglas, sin saber qué significan.

mod parser;
mod rules;
mod tokenizer;

pub(crate) use parser::{Parser, with_parser};
pub(crate) use rules::{
    BlockItem, RawAtRule, RawDeclaration, RawQualified, block_items, declarations, has_loose_end, is_any_value,
    mixes_block, rule_items, single_rule, split_important, top_level_items,
};
pub(crate) use tokenizer::{NumberToken, Token};
