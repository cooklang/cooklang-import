use super::{Extractor, ParsingContext};
use crate::model::Recipe;
use html_escape::decode_html_entities;
use log::debug;
use scraper::Selector;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::convert::TryFrom;

pub struct JsonLdExtractor;

impl JsonLdExtractor {
    fn convert_to_recipe(&self, json_ld_recipe: JsonLdRecipe, url: &str) -> Recipe {
        let recipe_name = json_ld_recipe.recipe_name();
        let mut metadata = HashMap::new();

        // Add source URL (primary key: source)
        metadata.insert("source".to_string(), url.to_string());

        // Map author
        if let Some(author) = json_ld_recipe.author {
            let author_name = match author {
                Author::String(name) => Some(name),
                Author::Object(obj) => obj.name,
                Author::Multiple(authors) => {
                    let names: Vec<String> = authors.into_iter().filter_map(|a| a.name).collect();
                    if names.is_empty() {
                        None
                    } else {
                        Some(names.join(", "))
                    }
                }
            };
            if let Some(name) = author_name {
                if !name.is_empty() {
                    metadata.insert("author".to_string(), name);
                }
            }
        }

        // Map servings (primary key according to Cooklang conventions)
        if let Some(yield_val) = json_ld_recipe.recipe_yield {
            let yield_str = match yield_val {
                RecipeYield::String(s) => s,
                RecipeYield::Number(n) => n.to_string(),
                RecipeYield::Array(arr) => {
                    // For arrays, prefer the descriptive version (e.g., "15 Stück") over just the number
                    arr.iter()
                        .find(|s| s.contains(char::is_alphabetic))
                        .or_else(|| arr.first())
                        .cloned()
                        .unwrap_or_default()
                }
            };
            if !yield_str.is_empty() {
                metadata.insert("servings".to_string(), yield_str);
            }
        }

        // Map course (primary key according to Cooklang conventions)
        if let Some(category) = json_ld_recipe.recipe_category {
            let category_str = match category {
                RecipeCategory::String(s) => s,
                RecipeCategory::Multiple(v) => v.join(", "),
            };
            if !category_str.is_empty() {
                metadata.insert("course".to_string(), category_str);
            }
        }

        // Map time fields (use specific keys, not duplicates)
        if let Some(total_time) = json_ld_recipe.total_time {
            if !total_time.is_empty() {
                metadata.insert("time required".to_string(), convert_duration(&total_time));
            }
        }

        if let Some(prep_time) = json_ld_recipe.prep_time {
            if !prep_time.is_empty() {
                metadata.insert("prep time".to_string(), convert_duration(&prep_time));
            }
        }

        if let Some(cook_time) = json_ld_recipe.cook_time {
            if !cook_time.is_empty() {
                metadata.insert("cook time".to_string(), convert_duration(&cook_time));
            }
        }

        // Map cuisine
        if let Some(cuisine) = json_ld_recipe.recipe_cuisine {
            let cuisine_str = match cuisine {
                RecipeCuisine::String(s) => s,
                RecipeCuisine::Multiple(v) => v.join(", "),
            };
            if !cuisine_str.is_empty() {
                metadata.insert("cuisine".to_string(), cuisine_str);
            }
        }

        // Map diet restrictions
        if let Some(diet) = json_ld_recipe.suitable_for_diet {
            let diet_str = match diet {
                SuitableForDiet::String(s) => clean_diet_value(&s),
                SuitableForDiet::Multiple(v) => v
                    .iter()
                    .map(|d| clean_diet_value(d))
                    .collect::<Vec<String>>()
                    .join(", "),
            };
            metadata.insert("diet".to_string(), diet_str);
        }

        // Map keywords as tags
        if let Some(keywords) = json_ld_recipe.keywords {
            let tags = match keywords {
                Keywords::String(s) => s,
                Keywords::Multiple(v) => v.join(", "),
            };
            if !tags.is_empty() {
                metadata.insert("tags".to_string(), tags);
            }
        }

        // Map nutrition information as nested YAML
        if let Some(nutrition) = &json_ld_recipe.nutrition {
            let mut nutrition_lines = Vec::new();
            if let Some(calories) = &nutrition.calories {
                if !calories.is_empty() {
                    nutrition_lines.push(format!("  calories: {}", calories));
                }
            }
            if let Some(fat) = &nutrition.fat_content {
                if !fat.is_empty() {
                    nutrition_lines.push(format!("  fat: {}", fat));
                }
            }
            if let Some(sat_fat) = &nutrition.saturated_fat_content {
                if !sat_fat.is_empty() {
                    nutrition_lines.push(format!("  saturated fat: {}", sat_fat));
                }
            }
            if let Some(carbs) = &nutrition.carbohydrate_content {
                if !carbs.is_empty() {
                    nutrition_lines.push(format!("  carbohydrates: {}", carbs));
                }
            }
            if let Some(sugar) = &nutrition.sugar_content {
                if !sugar.is_empty() {
                    nutrition_lines.push(format!("  sugar: {}", sugar));
                }
            }
            if let Some(protein) = &nutrition.protein_content {
                if !protein.is_empty() {
                    nutrition_lines.push(format!("  protein: {}", protein));
                }
            }
            if let Some(fiber) = &nutrition.fiber_content {
                if !fiber.is_empty() {
                    nutrition_lines.push(format!("  fiber: {}", fiber));
                }
            }
            if let Some(sodium) = &nutrition.sodium_content {
                if !sodium.is_empty() {
                    nutrition_lines.push(format!("  sodium: {}", sodium));
                }
            }
            if let Some(serving_size) = &nutrition.serving_size {
                if !serving_size.is_empty() {
                    nutrition_lines.push(format!("  serving size: {}", serving_size));
                }
            }
            if !nutrition_lines.is_empty() {
                metadata.insert(
                    "nutrition".to_string(),
                    format!("\n{}", nutrition_lines.join("\n")),
                );
            }
        }

        // Extract ingredients as Vec<String>
        let ingredients = match json_ld_recipe.recipe_ingredient {
            Some(RecipeIngredients::Strings(ingredients)) => ingredients
                .into_iter()
                .filter(|ing| !ing.trim().is_empty())
                .map(|ing| decode_html_symbols(&ing))
                .collect::<Vec<String>>(),
            Some(RecipeIngredients::Objects(ingredients)) => ingredients
                .into_iter()
                .filter(|ing| !ing.name.trim().is_empty())
                .map(|ing| {
                    let amount = ing.amount.as_deref().unwrap_or("").trim();
                    let name = decode_html_symbols(&ing.name);
                    if amount.is_empty() {
                        name
                    } else {
                        format!("{amount} {name}")
                    }
                })
                .collect::<Vec<String>>(),
            None => Vec::new(),
        };

        let instructions = match json_ld_recipe.recipe_instructions {
            Some(instructions) => match instructions {
                RecipeInstructions::String(instructions) => decode_html_symbols(&instructions),
                RecipeInstructions::Multiple(instructions) => instructions
                    .into_iter()
                    .map(|step| decode_html_symbols(&step))
                    .collect::<Vec<String>>()
                    .join("\n\n"),
                RecipeInstructions::MultipleObject(instructions) => instructions
                    .iter()
                    .map(|obj| decode_html_symbols(&obj.text))
                    .collect::<Vec<String>>()
                    .join("\n\n"),
                RecipeInstructions::HowTo(sections) => {
                    let mut texts = Vec::new();
                    for howto in sections {
                        match howto {
                            HowTo::HowToStep(step) => {
                                // Prefer text over name
                                if let Some(text) = step.text {
                                    texts.push(decode_html_symbols(&text));
                                } else if let Some(name) = step.name {
                                    texts.push(decode_html_symbols(&name));
                                }
                                if let Some(desc) = step.description {
                                    texts.push(decode_html_symbols(&desc));
                                }
                            }
                            HowTo::HowToSection(section) => {
                                // Add section header if present (with extra blank line before)
                                if let Some(section_name) = section.name {
                                    let header = format!(
                                        "\n## {}",
                                        decode_html_symbols(&section_name).trim_end_matches(':')
                                    );
                                    texts.push(header);
                                }
                                // Add steps from section
                                for step in section.item_list_element {
                                    if let Some(text) = step.text {
                                        texts.push(decode_html_symbols(&text));
                                    } else if let Some(name) = step.name {
                                        texts.push(decode_html_symbols(&name));
                                    }
                                    if let Some(desc) = step.description {
                                        texts.push(decode_html_symbols(&desc));
                                    }
                                }
                            }
                        }
                    }
                    texts.join("\n\n")
                }
                RecipeInstructions::NestedSections(sections) => {
                    let mut texts = Vec::new();
                    for outer_section in sections {
                        for howto in outer_section {
                            match howto {
                                HowTo::HowToStep(step) => {
                                    if let Some(text) = step.text {
                                        texts.push(decode_html_symbols(&text));
                                    } else if let Some(name) = step.name {
                                        texts.push(decode_html_symbols(&name));
                                    }
                                    if let Some(desc) = step.description {
                                        texts.push(decode_html_symbols(&desc));
                                    }
                                }
                                HowTo::HowToSection(section) => {
                                    // Add section header if present
                                    if let Some(section_name) = section.name {
                                        let header = format!(
                                            "## {}",
                                            decode_html_symbols(&section_name)
                                                .trim_end_matches(':')
                                        );
                                        texts.push(header);
                                    }
                                    // Add steps from section
                                    for step in section.item_list_element {
                                        if let Some(text) = step.text {
                                            texts.push(decode_html_symbols(&text));
                                        } else if let Some(name) = step.name {
                                            texts.push(decode_html_symbols(&name));
                                        }
                                        if let Some(desc) = step.description {
                                            texts.push(decode_html_symbols(&desc));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    texts.join("\n\n")
                }
            },
            None => String::new(),
        };

        Recipe {
            name: decode_html_symbols(&recipe_name),
            description: json_ld_recipe.description.and_then(|desc| match desc {
                DescriptionType::String(d) => {
                    let decoded = decode_html_symbols(&d);
                    if decoded.is_empty() {
                        None
                    } else {
                        Some(decoded)
                    }
                }
                DescriptionType::Object(d) => {
                    let decoded = decode_html_symbols(&d.text);
                    if decoded.is_empty() {
                        None
                    } else {
                        Some(decoded)
                    }
                }
            }),
            image: json_ld_recipe.image.map_or(vec![], |img| match img {
                ImageType::String(i) => vec![decode_html_symbols(&i)],
                ImageType::MultipleStrings(imgs) => {
                    imgs.into_iter().map(|i| decode_html_symbols(&i)).collect()
                }
                ImageType::MultipleObjects(imgs) => imgs.into_iter().map(|i| i.url).collect(),
                ImageType::None => vec![],
                ImageType::Object(i) => vec![i.url],
            }),
            ingredients,
            instructions,
            metadata,
        }
    }
}

#[derive(Debug, Deserialize)]
struct JsonLdRecipe {
    /// Recipe name — some sites (SeriousEats) use "headline" instead of "name"
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    headline: Option<String>,
    description: Option<DescriptionType>,
    image: Option<ImageType>,
    #[serde(rename = "recipeIngredient")]
    recipe_ingredient: Option<RecipeIngredients>,
    #[serde(rename = "recipeInstructions")]
    recipe_instructions: Option<RecipeInstructions>,
    #[serde(rename = "recipeYield")]
    recipe_yield: Option<RecipeYield>,
    /// Duration fields can be a string ("PT30M") or an object ({"@type": "Duration", ...})
    #[serde(
        rename = "prepTime",
        deserialize_with = "deserialize_duration",
        default
    )]
    prep_time: Option<String>,
    #[serde(
        rename = "cookTime",
        deserialize_with = "deserialize_duration",
        default
    )]
    cook_time: Option<String>,
    #[serde(
        rename = "totalTime",
        deserialize_with = "deserialize_duration",
        default
    )]
    total_time: Option<String>,
    #[serde(rename = "suitableForDiet")]
    suitable_for_diet: Option<SuitableForDiet>,
    #[serde(rename = "recipeCategory")]
    recipe_category: Option<RecipeCategory>,
    #[serde(rename = "recipeCuisine")]
    recipe_cuisine: Option<RecipeCuisine>,
    keywords: Option<Keywords>,
    author: Option<Author>,
    #[serde(default, deserialize_with = "deserialize_nutrition")]
    nutrition: Option<NutritionInformation>,
}

impl JsonLdRecipe {
    /// Get recipe name, preferring "name" over "headline"
    fn recipe_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.headline.clone())
            .unwrap_or_default()
    }
}

/// Deserialize a duration field that can be a string or a Duration object.
/// SeriousEats uses: {"@type": "Duration", "minValue": "PT330M", "maxValue": "PT510M"}
fn deserialize_duration<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<Value> = Option::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(Value::Object(map)) => {
            // Try maxValue first, then minValue, then any string value
            if let Some(Value::String(s)) = map.get("maxValue") {
                Ok(Some(s.clone()))
            } else if let Some(Value::String(s)) = map.get("minValue") {
                Ok(Some(s.clone()))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

/// Read one nutrition value. Strings are kept as written. A bare number is in
/// schema.org's unit for that property, so the unit is added. Any other shape
/// (null, list, object, bool) drops only that value.
fn nutrition_value(value: Option<&Value>, unit: &str) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(format!("{} {}", n, unit)),
        _ => None,
    }
}

/// Read `nutrition` leniently. Only an object is used; an empty list, null or
/// any other shape is ignored so the rest of the recipe is still imported.
fn deserialize_nutrition<'de, D>(deserializer: D) -> Result<Option<NutritionInformation>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<Value> = Option::deserialize(deserializer)?;
    let Some(Value::Object(map)) = value else {
        return Ok(None);
    };
    let field = |key: &str, unit: &str| nutrition_value(map.get(key), unit);
    Ok(Some(NutritionInformation {
        calories: field("calories", "kcal"),
        fat_content: field("fatContent", "g"),
        saturated_fat_content: field("saturatedFatContent", "g"),
        carbohydrate_content: field("carbohydrateContent", "g"),
        sugar_content: field("sugarContent", "g"),
        protein_content: field("proteinContent", "g"),
        fiber_content: field("fiberContent", "g"),
        sodium_content: field("sodiumContent", "mg"),
        serving_size: field("servingSize", "").map(|s| s.trim_end().to_string()),
    }))
}

#[derive(Debug, Deserialize)]
struct NutritionInformation {
    calories: Option<String>,
    #[serde(rename = "fatContent")]
    fat_content: Option<String>,
    #[serde(rename = "saturatedFatContent")]
    saturated_fat_content: Option<String>,
    #[serde(rename = "carbohydrateContent")]
    carbohydrate_content: Option<String>,
    #[serde(rename = "sugarContent")]
    sugar_content: Option<String>,
    #[serde(rename = "proteinContent")]
    protein_content: Option<String>,
    #[serde(rename = "fiberContent")]
    fiber_content: Option<String>,
    #[serde(rename = "sodiumContent")]
    sodium_content: Option<String>,
    #[serde(rename = "servingSize")]
    serving_size: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ImageObject {
    url: String,
}

#[derive(Debug, Deserialize)]
struct TextObject {
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum DescriptionType {
    String(String),
    Object(TextObject),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ImageType {
    None,
    String(String),
    Object(ImageObject),
    // potentially multiple images as objects
    MultipleStrings(Vec<String>),
    MultipleObjects(Vec<ImageObject>),
}

#[derive(Debug, Deserialize)]
struct RecipeInstructionObject {
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RecipeIngredients {
    Strings(Vec<String>),
    Objects(Vec<IngredientObject>),
}

#[derive(Debug, Deserialize)]
struct IngredientObject {
    name: String,
    amount: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RecipeInstructions {
    String(String),
    Multiple(Vec<String>),
    MultipleObject(Vec<RecipeInstructionObject>),
    HowTo(Vec<HowTo>),
    NestedSections(Vec<Vec<HowTo>>),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "@type")]
enum HowTo {
    HowToStep(HowToStep),
    HowToSection(HowToSection),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "@type")]
struct HowToStep {
    text: Option<String>,
    description: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "@type")]
struct HowToSection {
    /// Section name/title (e.g., "How to Make Meat Sauce")
    name: Option<String>,
    /// schema.org lets a single-valued property be written as the bare object
    /// instead of a one-element array, and sites do: cooking.nytimes.com writes
    /// every section that way. Typing this as a plain sequence made serde reject
    /// the entire recipe, and the untagged `RecipeInstructions` enum swallowed the
    /// reason ("did not match any variant").
    #[serde(rename = "itemListElement", deserialize_with = "one_or_many")]
    item_list_element: Vec<HowToStep>,
}

/// Accept either a single `T` or a sequence of them, always yielding a `Vec`.
fn one_or_many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany<T> {
        One(T),
        Many(Vec<T>),
    }

    Ok(match OneOrMany::<T>::deserialize(deserializer)? {
        OneOrMany::One(item) => vec![item],
        OneOrMany::Many(items) => items,
    })
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RecipeYield {
    String(String),
    Number(i32),
    Array(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum SuitableForDiet {
    String(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Keywords {
    String(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Author {
    String(String),
    Object(AuthorObject),
    Multiple(Vec<AuthorObject>),
}

#[derive(Debug, Deserialize)]
struct AuthorObject {
    name: Option<String>,
    #[serde(rename = "@id")]
    _id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RecipeCategory {
    String(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RecipeCuisine {
    String(String),
    Multiple(Vec<String>),
}

impl TryFrom<&Value> for JsonLdRecipe {
    type Error = serde_json::Error;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        serde_json::from_value(value.clone())
    }
}

fn decode_html_symbols(text: &str) -> String {
    // First decode HTML entities (e.g., &lt; -> <), then strip HTML tags
    // Need to decode twice to handle double-encoded entities
    let first_decode = decode_html_entities(text);
    let second_decode = decode_html_entities(&first_decode);
    // Now strip the HTML tags
    strip_html_tags(&second_decode)
}

/// Strip HTML tags from text, converting block elements to newlines
fn strip_html_tags(html: &str) -> String {
    // If there are no HTML tags, return as-is
    if !html.contains('<') {
        return html.to_string();
    }

    // Parse as HTML fragment and extract text
    let fragment = scraper::Html::parse_fragment(html);
    let mut result = String::new();

    extract_text_recursive(fragment.root_element(), &mut result);

    // Clean up the result: normalize whitespace and trim
    let cleaned = result
        .lines()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");

    cleaned
}

/// Recursively extract text from HTML element, adding newlines for block elements
fn extract_text_recursive(element: scraper::ElementRef, result: &mut String) {
    for child in element.children() {
        if let Some(text) = child.value().as_text() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                // Don't add space before punctuation
                let starts_with_punct = trimmed.starts_with(['.', ',', '!', '?', ':', ';', ')']);
                if !result.is_empty()
                    && !result.ends_with('\n')
                    && !result.ends_with(' ')
                    && !starts_with_punct
                {
                    result.push(' ');
                }
                result.push_str(trimmed);
            }
        } else if let Some(el) = child.value().as_element() {
            let tag_name = el.name();

            // Block elements that should have newlines
            let is_block = matches!(
                tag_name,
                "p" | "div"
                    | "br"
                    | "li"
                    | "ul"
                    | "ol"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "tr"
                    | "blockquote"
                    | "pre"
                    | "hr"
            );

            if is_block && !result.is_empty() && !result.ends_with('\n') {
                result.push('\n');
            }

            // Recurse into child element
            if let Some(child_ref) = scraper::ElementRef::wrap(child) {
                extract_text_recursive(child_ref, result);
            }

            // Add newline after block elements
            if is_block && !result.is_empty() && !result.ends_with('\n') {
                result.push('\n');
            }
        }
    }
}

fn clean_diet_value(diet: &str) -> String {
    // Remove schema.org URLs and clean up diet values
    diet.trim_start_matches("https://schema.org/")
        .trim_start_matches("http://schema.org/")
        .replace("Diet", "")
        .trim()
        .to_string()
}

fn convert_duration(duration: &str) -> String {
    // Convert ISO 8601 duration to human-readable format
    // e.g., PT30M -> 30 minutes, PT1H30M -> 1 hour 30 minutes
    // Also handle ranges like PT15-20M and seconds like PT5400.0S
    if let Some(duration) = duration.strip_prefix("PT") {
        let mut result = String::new();

        // Handle hours
        if let Some(h_pos) = duration.find('H') {
            let hours: u32 = duration[..h_pos].parse().unwrap_or(0);
            result.push_str(&format!(
                "{} hour{}",
                hours,
                if hours == 1 { "" } else { "s" }
            ));
        }

        // Handle minutes (including ranges)
        if let Some(m_pos) = duration.find('M') {
            let start = duration.find('H').map(|p| p + 1).unwrap_or(0);
            let minutes_str = &duration[start..m_pos];

            // Check if it's a range (e.g., "15-20")
            if minutes_str.contains('-') {
                // For ranges, just use the full range string
                if !result.is_empty() {
                    result.push(' ');
                }
                result.push_str(&format!("{minutes_str} minutes"));
            } else if let Ok(minutes) = minutes_str.parse::<u32>() {
                // Convert minutes > 60 to hours and minutes
                if minutes >= 60 {
                    let hours = minutes / 60;
                    let remaining_minutes = minutes % 60;

                    if !result.is_empty() {
                        result.push(' ');
                    }
                    result.push_str(&format!(
                        "{} hour{}",
                        hours,
                        if hours == 1 { "" } else { "s" }
                    ));

                    if remaining_minutes > 0 {
                        result.push_str(&format!(
                            " {} minute{}",
                            remaining_minutes,
                            if remaining_minutes == 1 { "" } else { "s" }
                        ));
                    }
                } else {
                    if !result.is_empty() {
                        result.push(' ');
                    }
                    result.push_str(&format!(
                        "{} minute{}",
                        minutes,
                        if minutes == 1 { "" } else { "s" }
                    ));
                }
            }
        }

        // Handle seconds (including decimal values like 5400.0S)
        if let Some(s_pos) = duration.find('S') {
            let start = duration.rfind(['H', 'M']).map(|p| p + 1).unwrap_or(0);
            let seconds_str = &duration[start..s_pos];

            if let Ok(seconds) = seconds_str.parse::<f64>() {
                let total_minutes = (seconds / 60.0).round() as u32;
                let hours = total_minutes / 60;
                let minutes = total_minutes % 60;

                result.clear(); // Clear any existing result

                if hours > 0 {
                    result.push_str(&format!(
                        "{} hour{}",
                        hours,
                        if hours == 1 { "" } else { "s" }
                    ));
                }

                if minutes > 0 {
                    if !result.is_empty() {
                        result.push(' ');
                    }
                    result.push_str(&format!(
                        "{} minute{}",
                        minutes,
                        if minutes == 1 { "" } else { "s" }
                    ));
                }
            }
        }

        if result.is_empty() {
            duration.to_string()
        } else {
            result
        }
    } else {
        duration.to_string()
    }
}

fn is_recipe_type(value: &Value) -> bool {
    if let Some(type_value) = value.get("@type") {
        // Handle @type as a string: "@type": "Recipe"
        if let Some(type_str) = type_value.as_str() {
            return type_str.eq_ignore_ascii_case("recipe");
        }
        // Handle @type as an array: "@type": ["Recipe"]
        if let Some(type_arr) = type_value.as_array() {
            return type_arr
                .iter()
                .any(|t| t.as_str().is_some_and(|s| s.eq_ignore_ascii_case("recipe")));
        }
    }
    false
}

/// Whether a JSON-LD node carries actual recipe content rather than SEO-only
/// metadata. Sites commonly emit a Recipe block with just name/image/author.
fn has_recipe_content(value: &Value) -> bool {
    let non_empty = |key: &str| match value.get(key) {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        _ => false,
    };
    non_empty("recipeIngredient") || non_empty("ingredients") || non_empty("recipeInstructions")
}

impl Extractor for JsonLdExtractor {
    fn parse(&self, context: &ParsingContext) -> Result<Recipe, Box<dyn std::error::Error>> {
        debug!("JsonLdExtractor: Starting parse for URL: {}", context.url);
        let selector = Selector::parse("script[type='application/ld+json']").unwrap();
        let document = &context.document;

        let scripts: Vec<_> = document.select(&selector).collect();
        debug!(
            "JsonLdExtractor: Found {} JSON-LD script tags",
            scripts.len()
        );

        // Try each script element until we find a valid recipe
        for (index, script) in scripts.iter().enumerate() {
            let raw_json = script.inner_html();
            debug!(
                "JsonLdExtractor: Script {} raw content: {}",
                index, raw_json
            );

            let cleaned_json = sanitize_json(&raw_json);
            match serde_json::from_str::<Value>(&cleaned_json) {
                Ok(json_ld) => {
                    debug!(
                        "JsonLdExtractor: Successfully parsed JSON-LD {}: {:#?}",
                        index, json_ld
                    );

                    // Every node the document can carry a recipe in: the root
                    // itself, the members of a top-level array, and the members of
                    // @graph. These are gathered before any is chosen because a
                    // document can be several of them at once — thekitchn.com
                    // publishes an empty `@type: Recipe` at the root *and* the real
                    // recipe inside @graph, and matching the root on type alone
                    // selected the stub and never looked further.
                    let mut candidates: Vec<&Value> = vec![&json_ld];
                    if let Some(arr) = json_ld.as_array() {
                        debug!("JsonLdExtractor: JSON-LD is an array");
                        candidates.extend(arr.iter());
                    }
                    if let Some(arr) = json_ld.get("@graph").and_then(|g| g.as_array()) {
                        debug!("JsonLdExtractor: Found @graph");
                        candidates.extend(arr.iter());
                    }

                    // Prefer a node that actually carries recipe content; fall back
                    // to a Recipe-typed node only if none does.
                    let recipe_json = candidates
                        .iter()
                        .copied()
                        .find(|item| is_recipe_type(item) && has_recipe_content(item))
                        .or_else(|| {
                            candidates.iter().copied().find(|item| {
                                is_recipe_type(item) || item.get("recipeInstructions").is_some()
                            })
                        });

                    if let Some(recipe) = recipe_json {
                        debug!("JsonLdExtractor: Found recipe JSON: {:#?}", recipe);
                        match JsonLdRecipe::try_from(recipe) {
                            Ok(recipe) => {
                                debug!("JsonLdExtractor: Successfully converted to JsonLdRecipe");
                                let converted = self.convert_to_recipe(recipe, &context.url);
                                // Many sites publish an SEO-only Recipe block: name,
                                // image, author and times, but no recipeIngredient and
                                // no recipeInstructions. Returning that as a success
                                // hands the caller an empty recipe and stops the
                                // pipeline before microdata, html_class and the LLM
                                // fallback ever run. Keep scanning instead.
                                if converted.ingredients.is_empty()
                                    && converted.instructions.trim().is_empty()
                                {
                                    debug!(
                                        "JsonLdExtractor: Script {} is an SEO stub \
                                         (no ingredients, no instructions) - skipping",
                                        index
                                    );
                                } else {
                                    return Ok(converted);
                                }
                            }
                            Err(e) => {
                                debug!("JsonLdExtractor: Failed to convert to JsonLdRecipe: {}", e);
                            }
                        }
                    }
                }
                Err(e) => {
                    debug!("JsonLdExtractor: Failed to parse JSON-LD {}: {}", index, e);
                }
            }
        }

        let error_msg = "No valid recipe found in any JSON-LD script";
        debug!("JsonLdExtractor: {}", error_msg);
        Err(error_msg.into())
    }
}

fn sanitize_json(json_str: &str) -> String {
    debug!("Original JSON: {}", json_str);

    let mut minified = String::with_capacity(json_str.len());
    let mut in_string = false;
    let mut prev_char = None;
    let mut depth = 0;
    let chars: Vec<char> = json_str.chars().collect();

    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' if prev_char != Some('\\') => {
                in_string = !in_string;
                if !in_string {
                    // We're ending a string - check if we need a comma
                    let rest_chars = chars.get(i + 1..).unwrap_or(&[]);
                    let next_char = rest_chars.iter().find(|c| !c.is_whitespace());
                    if !matches!(prev_char, Some(',') | Some('[') | Some('{'))
                        && matches!(next_char, Some('"' | '[' | '{'))
                    {
                        debug!("Adding missing comma after string");
                        minified.push('"');
                        minified.push(',');
                        prev_char = Some(',');
                        continue;
                    }
                }
                minified.push(c);
            }
            '[' | '{' if !in_string => {
                depth += 1;
                minified.push(c);
            }
            ']' | '}' if !in_string => {
                depth -= 1;
                minified.push(c);
                // Check if we need a comma after array/object closing
                if let Some(rest_chars) = chars.get(i + 1..) {
                    let next_char = rest_chars.iter().find(|&&c| !c.is_whitespace());
                    if depth > 0 && matches!(next_char, Some(&'"')) {
                        debug!("Adding missing comma after array/object closing");
                        minified.push(',');
                        prev_char = Some(',');
                        continue;
                    }
                }
            }
            ',' if !in_string => {
                // Avoid duplicate commas
                if prev_char != Some(',') {
                    minified.push(c);
                }
            }
            ':' if !in_string => {
                // Handle malformed key-value pairs
                if prev_char == Some(',') {
                    minified.pop(); // Remove the extra comma
                }
                minified.push(c);
            }
            _ => {
                if in_string || !c.is_whitespace() {
                    minified.push(c);
                }
            }
        }
        prev_char = Some(c);
    }

    // Clean up any remaining issues
    let cleaned = minified
        .replace(",]", "]")
        .replace(",}", "}")
        .replace(",,", ",")
        .replace(",:,", ":")
        .replace(":,", ":")
        .replace(",:", ":");

    debug!("Sanitized JSON: {}", cleaned);
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;
    use scraper::Html;

    fn create_html_document(json_ld: &str) -> String {
        format!(
            r#"
            <!DOCTYPE html>
            <html>
            <head>
                <script type="application/ld+json">
                    {json_ld}
                </script>
            </head>
            <body></body>
            </html>
            "#
        )
    }

    // --- Regression: SEO-stub Recipe blocks (production failures 2026-08-17..24) ---
    //
    // joshuaweissman.com, uitpaulineskeuken.nl, saborintenso.com and others ship a
    // JSON-LD Recipe carrying only SEO metadata (name/image/author/times) with no
    // recipeIngredient and no recipeInstructions. Accepting those as a successful
    // extraction short-circuits the whole pipeline: microdata, html_class and the
    // LLM fallback never run, and the caller gets an empty recipe that surfaces as
    // "No recipe found in the text".

    #[test]
    fn test_stub_recipe_without_ingredients_or_instructions_is_rejected() {
        // Shape taken verbatim from joshuaweissman.com's cuban-sandwich page.
        let json_ld = r#"{
            "@context": "https://schema.org",
            "@type": "Recipe",
            "name": "The Best Cuban Sandwich",
            "image": "https://example.com/img.jpg",
            "author": {"@type": "Person", "name": "Joshua Weissman"},
            "prepTime": "PT20M",
            "cookTime": "PT30M",
            "recipeYield": "4"
        }"#;
        let html = create_html_document(json_ld);
        let context = ParsingContext {
            url: "https://www.joshuaweissman.com/recipes/the-best-cuban-sandwich-recipe"
                .to_string(),
            document: Html::parse_document(&html),
            texts: None,
        };
        let result = JsonLdExtractor.parse(&context);
        assert!(
            result.is_err(),
            "stub Recipe with no ingredients and no instructions must not count as \
             a successful extraction, got: {:?}",
            result.map(|r| (r.name, r.ingredients, r.instructions))
        );
    }

    #[test]
    fn test_stub_recipe_falls_through_to_later_script_with_real_recipe() {
        // A page can carry a stub block first and the real recipe in a later block.
        // The stub must not stop the scan.
        let html = format!(
            r#"<!DOCTYPE html><html><head>
               <script type="application/ld+json">{stub}</script>
               <script type="application/ld+json">{real}</script>
               </head><body></body></html>"#,
            stub = r#"{"@context":"https://schema.org","@type":"Recipe","name":"Stub"}"#,
            real = r#"{"@context":"https://schema.org","@type":"Recipe","name":"Real Recipe",
                       "recipeIngredient":["200 g flour","2 eggs"],
                       "recipeInstructions":[{"@type":"HowToStep","text":"Mix and bake."}]}"#,
        );
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document: Html::parse_document(&html),
            texts: None,
        };
        let recipe = JsonLdExtractor
            .parse(&context)
            .expect("should skip the stub and find the real recipe");
        assert_eq!(recipe.name, "Real Recipe");
        assert_eq!(recipe.ingredients.len(), 2);
    }

    #[test]
    fn test_recipe_with_only_ingredients_is_still_accepted() {
        // Ingredient-only recipes are legitimate; only *both* fields empty is a stub.
        let json_ld = r#"{
            "@context": "https://schema.org",
            "@type": "Recipe",
            "name": "Spice Mix",
            "recipeIngredient": ["1 tbsp cumin", "1 tsp salt"]
        }"#;
        let html = create_html_document(json_ld);
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document: Html::parse_document(&html),
            texts: None,
        };
        let recipe = JsonLdExtractor
            .parse(&context)
            .expect("ingredient-only recipe is valid");
        assert_eq!(recipe.ingredients.len(), 2);
    }

    #[test]
    fn test_parse_success() {
        let html = "<html><body>Test</body></html>";
        let document = Html::parse_document(html);
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document,
            texts: None,
        };
        let extractor = JsonLdExtractor;
        // Just verify that parse returns an error for invalid input
        assert!(extractor.parse(&context).is_err());
    }

    #[test]
    fn test_parse_basic_recipe() {
        let extractor = JsonLdExtractor;
        let json_ld = r#"
        {
            "@context": "https://schema.org/",
            "@type": "Recipe",
            "name": "Chocolate Chip Cookies",
            "description": "Delicious homemade cookies",
            "image": "https://example.com/cookie.jpg",
            "recipeIngredient": ["flour", "sugar", "chocolate chips"],
            "recipeInstructions": "Mix ingredients. Bake at 350F for 10 minutes.",
            "author": "Jane Doe",
            "prepTime": "PT15M",
            "cookTime": "PT10M",
            "totalTime": "PT25M",
            "recipeYield": "24 cookies",
            "recipeCategory": "Dessert",
            "recipeCuisine": "American",
            "keywords": "chocolate, cookies, baking"
        }
        "#;
        let html_str = create_html_document(json_ld);
        let document = Html::parse_document(&html_str);
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document,
            texts: None,
        };

        let result = extractor.parse(&context).unwrap();

        assert_eq!(result.name, "Chocolate Chip Cookies");
        assert_eq!(
            result.description,
            Some("Delicious homemade cookies".to_string())
        );
        assert_eq!(result.image, vec!["https://example.com/cookie.jpg"]);
        assert_eq!(
            result.ingredients,
            vec!["flour", "sugar", "chocolate chips"]
        );
        assert_eq!(
            result.instructions,
            "Mix ingredients. Bake at 350F for 10 minutes."
        );

        // Test metadata mappings
        assert_eq!(result.metadata.get("source").unwrap(), "http://example.com");
        assert_eq!(result.metadata.get("author").unwrap(), "Jane Doe");
        assert_eq!(result.metadata.get("prep time").unwrap(), "15 minutes");
        assert_eq!(result.metadata.get("cook time").unwrap(), "10 minutes");
        assert_eq!(result.metadata.get("time required").unwrap(), "25 minutes");
        assert_eq!(result.metadata.get("servings").unwrap(), "24 cookies");
        assert_eq!(result.metadata.get("course").unwrap(), "Dessert");
        assert_eq!(result.metadata.get("cuisine").unwrap(), "American");
        assert_eq!(
            result.metadata.get("tags").unwrap(),
            "chocolate, cookies, baking"
        );
    }

    #[test]
    fn test_duration_conversion() {
        assert_eq!(convert_duration("PT30M"), "30 minutes");
        assert_eq!(convert_duration("PT1H"), "1 hour");
        assert_eq!(convert_duration("PT1H30M"), "1 hour 30 minutes");
        assert_eq!(convert_duration("PT90M"), "1 hour 30 minutes");
        assert_eq!(convert_duration("PT2H15M"), "2 hours 15 minutes");
        assert_eq!(convert_duration("invalid"), "invalid");
        // Test ranges
        assert_eq!(convert_duration("PT15-20M"), "15-20 minutes");
        assert_eq!(convert_duration("PT25-30M"), "25-30 minutes");
        // Test seconds
        assert_eq!(convert_duration("PT5400S"), "1 hour 30 minutes");
        assert_eq!(convert_duration("PT5400.0S"), "1 hour 30 minutes");
        assert_eq!(convert_duration("PT300S"), "5 minutes");
        // Test large minute values
        assert_eq!(convert_duration("PT150M"), "2 hours 30 minutes");
        assert_eq!(convert_duration("PT180M"), "3 hours");
        assert_eq!(convert_duration("PT65M"), "1 hour 5 minutes");
    }

    #[test]
    fn test_metadata_with_source_url() {
        let extractor = JsonLdExtractor;
        let json_ld = r#"
        {
            "@context": "https://schema.org/",
            "@type": "Recipe",
            "name": "Test Recipe",
            "description": "A test recipe",
            "image": "https://example.com/image.jpg",
            "recipeIngredient": ["ingredient 1"],
            "recipeInstructions": "Step 1",
            "suitableForDiet": "GlutenFree",
            "keywords": ["healthy", "quick", "easy"]
        }
        "#;
        let html_str = create_html_document(json_ld);
        let document = Html::parse_document(&html_str);
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document,
            texts: None,
        };

        let result = extractor.parse(&context).unwrap();

        assert_eq!(result.metadata.get("diet").unwrap(), "GlutenFree");
        assert_eq!(result.metadata.get("tags").unwrap(), "healthy, quick, easy");
    }

    #[test]
    fn test_parse_recipe_with_array() {
        let extractor = JsonLdExtractor;
        let json_ld = r#"
        [
            {
                "@context": "https://schema.org/",
                "@type": "Recipe",
                "name": "Pasta Carbonara",
                "description": "Classic Italian pasta dish",
                "image": ["https://example.com/carbonara1.jpg", "https://example.com/carbonara2.jpg"],
                "recipeIngredient": ["spaghetti", "eggs", "bacon", "cheese"],
                "recipeInstructions": [
                    {"@type": "HowToStep", "text": "Cook pasta"},
                    {"@type": "HowToStep", "text": "Fry bacon"},
                    {"@type": "HowToStep", "text": "Mix eggs and cheese"},
                    {"@type": "HowToStep", "text": "Combine all ingredients"}
                ],
                "author": {
                    "@type": "Person",
                    "name": "Chef Mario"
                },
                "recipeYield": 4,
                "suitableForDiet": ["GlutenFree", "LowCarb"],
                "recipeCuisine": "Italian"
            },
            {
                "@type": "WebSite",
                "name": "Recipe Website"
            }
        ]
        "#;
        let html_str = create_html_document(json_ld);
        let document = Html::parse_document(&html_str);
        let context = ParsingContext {
            url: "http://example.com".to_string(),
            document,
            texts: None,
        };

        let result = extractor.parse(&context).unwrap();

        assert_eq!(result.name, "Pasta Carbonara");
        assert_eq!(
            result.description,
            Some("Classic Italian pasta dish".to_string())
        );
        assert_eq!(
            result.image,
            vec![
                "https://example.com/carbonara1.jpg",
                "https://example.com/carbonara2.jpg"
            ]
        );
        assert_eq!(
            result.ingredients,
            vec!["spaghetti", "eggs", "bacon", "cheese"]
        );
        assert_eq!(
            result.instructions,
            "Cook pasta\n\nFry bacon\n\nMix eggs and cheese\n\nCombine all ingredients"
        );

        // Test metadata extraction for complex types
        assert_eq!(result.metadata.get("author").unwrap(), "Chef Mario");
        assert_eq!(result.metadata.get("servings").unwrap(), "4");
        assert_eq!(result.metadata.get("diet").unwrap(), "GlutenFree, LowCarb");
        assert_eq!(result.metadata.get("cuisine").unwrap(), "Italian");
    }

    #[test]
    fn test_strip_html_tags() {
        // Test simple HTML
        let html = "<ul><li>Step 1</li><li>Step 2</li></ul>";
        let result = strip_html_tags(html);
        assert_eq!(result, "Step 1\nStep 2");

        // Test with strong tags
        let html = "<li>Chop the <strong>potatoes</strong> lengthways</li>";
        let result = strip_html_tags(html);
        assert_eq!(result, "Chop the potatoes lengthways");

        // Test with paragraph
        let html = "<p>TIP: Use two baking trays if necessary.</p>";
        let result = strip_html_tags(html);
        assert_eq!(result, "TIP: Use two baking trays if necessary.");

        // Test text without HTML
        let text = "Plain text without tags";
        let result = strip_html_tags(text);
        assert_eq!(result, "Plain text without tags");
    }

    #[test]
    fn test_decode_html_symbols_strips_tags() {
        let html = "<ul>\n<li>Preheat your oven to 240°C.</li>\n<li>Chop the <strong>potatoes</strong>.</li>\n</ul>";
        let result = decode_html_symbols(html);
        assert!(
            !result.contains("<ul>"),
            "Should not contain <ul>: {}",
            result
        );
        assert!(
            !result.contains("<li>"),
            "Should not contain <li>: {}",
            result
        );
        assert!(
            !result.contains("<strong>"),
            "Should not contain <strong>: {}",
            result
        );
        assert!(
            result.contains("Preheat your oven to 240°C."),
            "Should contain the text: {}",
            result
        );
        assert!(
            result.contains("Chop the potatoes."),
            "Should contain the text: {}",
            result
        );
    }

    // --- Issue #99: nutrition must never prevent a recipe from being imported ---

    fn parse_recipe_with_nutrition(nutrition_json: &str) -> Recipe {
        let json_ld = format!(
            r#"{{
            "@context": "https://schema.org",
            "@type": "Recipe",
            "name": "Soup",
            "recipeIngredient": ["water", "salt"],
            "recipeInstructions": "Boil the water and add salt.",
            "nutrition": {nutrition_json}
        }}"#
        );
        let html = create_html_document(&json_ld);
        let context = ParsingContext {
            url: "https://example.com/soup".to_string(),
            document: Html::parse_document(&html),
            texts: None,
        };
        JsonLdExtractor
            .parse(&context)
            .expect("nutrition must not prevent the recipe from being imported")
    }

    #[test]
    fn test_numeric_nutrition_values_get_schema_org_units() {
        let recipe = parse_recipe_with_nutrition(
            r#"{"calories": 240, "fatContent": 9.5, "sodiumContent": 120, "servingSize": 2}"#,
        );
        let nutrition = recipe
            .metadata
            .get("nutrition")
            .expect("nutrition metadata");
        assert!(nutrition.contains("calories: 240 kcal"), "{nutrition}");
        assert!(nutrition.contains("fat: 9.5 g"), "{nutrition}");
        assert!(nutrition.contains("sodium: 120 mg"), "{nutrition}");
        assert!(
            nutrition.contains("serving size: 2\n") || nutrition.ends_with("serving size: 2"),
            "{nutrition}"
        );
    }

    #[test]
    fn test_unreadable_nutrition_shapes_keep_the_recipe() {
        for shape in ["[]", "null", "\"240 kcal\"", "5", "true"] {
            let recipe = parse_recipe_with_nutrition(shape);
            assert_eq!(recipe.name, "Soup", "shape {shape}");
            assert!(!recipe.metadata.contains_key("nutrition"), "shape {shape}");
        }
    }

    #[test]
    fn test_unreadable_nutrition_field_drops_only_that_field() {
        let recipe = parse_recipe_with_nutrition(
            r#"{"calories": "240 kcal", "fatContent": null, "proteinContent": ["9 g"], "sugarContent": 3}"#,
        );
        let nutrition = recipe
            .metadata
            .get("nutrition")
            .expect("nutrition metadata");
        assert!(nutrition.contains("calories: 240 kcal"), "{nutrition}");
        assert!(nutrition.contains("sugar: 3 g"), "{nutrition}");
        assert!(!nutrition.contains("fat:"), "{nutrition}");
        assert!(!nutrition.contains("protein:"), "{nutrition}");
    }
}
