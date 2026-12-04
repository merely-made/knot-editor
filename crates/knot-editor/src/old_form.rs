// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! The refusal for a file or record in a form this build no longer reads.

/// Names the file or record and the form it is in. The caller leaves it alone.
pub fn refusal(file: impl std::fmt::Display, form: &str) -> String {
    format!("{file} is in an old form this build does not read ({form}); it is left as it is")
}
