pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "conic"
include(":app")
// The core .aar, built from source for now. CI will publish it (M7) and the
// app will take it from a Maven repository instead, with no Rust toolchain.
include(":core")
project(":core").projectDir = file("../../core/ffi/android")
