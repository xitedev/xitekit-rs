use std::borrow::Cow;

/// A name of a column, field, filter or sort key: a string, or a typed column of a model.
///
/// With the feature `laravel-rust-columns`, a laravel-rust model column (`Post::title`) is a
/// `ColumnRef`, so renaming or removing the model field breaks the build instead of the page.
/// The wire name is the database column's name. Strings are copied; only model columns
/// borrow their `&'static` name. Every type that was `Into<String>` is a `ColumnRef`, and so
/// is a reference to any `ColumnRef` (`&&str`, `&Cow<str>`, `&Column<M, T>`); a generic
/// helper that forwards an `impl Into<String>` needs the bound `impl ColumnRef` instead.
pub trait ColumnRef {
    /// The name sent on the wire.
    fn column_name(&self) -> Cow<'static, str>;

    /// The name as an owned string.
    fn into_column_name(self) -> String
    where
        Self: Sized,
    {
        self.column_name().into_owned()
    }
}

impl ColumnRef for str {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_owned())
    }
}

impl ColumnRef for String {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Owned(self.clone())
    }

    fn into_column_name(self) -> String {
        self
    }
}

impl<T: ColumnRef + ?Sized> ColumnRef for &T {
    fn column_name(&self) -> Cow<'static, str> {
        (**self).column_name()
    }
}

impl<T: ColumnRef + ?Sized> ColumnRef for &mut T {
    fn column_name(&self) -> Cow<'static, str> {
        (**self).column_name()
    }
}

impl ColumnRef for Box<str> {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }

    fn into_column_name(self) -> String {
        self.into_string()
    }
}

impl ColumnRef for Cow<'_, str> {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Owned(self.clone().into_owned())
    }

    fn into_column_name(self) -> String {
        self.into_owned()
    }
}

impl ColumnRef for char {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[cfg(feature = "laravel-rust-columns")]
impl<M, T> ColumnRef for laravel::model::Column<M, T> {
    fn column_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::ColumnRef;
    use std::borrow::Cow;

    #[test]
    fn every_string_form_is_its_own_name() {
        let owned = String::from("title");
        let mut text = String::from("title");
        let cow: Cow<'_, str> = Cow::Borrowed("title");
        assert_eq!("title".into_column_name(), "title");
        assert_eq!((&"title").into_column_name(), "title");
        assert_eq!(text.as_mut_str().into_column_name(), "title");
        assert_eq!((&owned).into_column_name(), "title");
        assert_eq!(owned.clone().into_column_name(), "title");
        assert_eq!(Box::<str>::from("title").into_column_name(), "title");
        assert_eq!((&cow).into_column_name(), "title");
        assert_eq!(cow.into_column_name(), "title");
        assert_eq!('x'.into_column_name(), "x");
    }
}
