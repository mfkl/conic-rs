// The core as an Android library (.aar): libconic_ffi.so built by cargo-ndk,
// the pinned libvlc.so (and libc++_shared.so when the build needs it) from
// engine/dist, and the UniFFI Kotlin bindings.
//
// Needs the Rust toolchain, cargo-ndk and `python engine/fetch.py
// android-<abi>` for each ABI. -Pconic.abis=x86_64 builds one ABI only.

plugins {
    id("com.android.library")
}

val repo = rootDir.resolve("../..").canonicalFile
val coreDir = repo.resolve("core")
val abis = (findProperty("conic.abis") as String? ?: "x86_64,arm64-v8a").split(",").map { it.trim() }
val rustProfile = if ((findProperty("conic.rustDebug") as String?) == "true") "debug" else "release"
val jniOut = layout.buildDirectory.dir("rust/jniLibs")
val bindingsOut = layout.buildDirectory.dir("generated/uniffi/kotlin")

android {
    namespace = "org.videolan.conic.core"
    compileSdk = 36
    ndkVersion = "30.0.16248370"
    defaultConfig {
        minSdk = 23
        consumerProguardFiles("consumer-rules.pro")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets["main"].jniLibs.srcDir(jniOut.get().asFile)
    sourceSets["main"].kotlin.srcDir(bindingsOut.get().asFile)
}

dependencies {
    api("net.java.dev.jna:jna:5.19.1@aar")
}

val ndkDir = androidComponents.sdkComponents.ndkDirectory

val cargoNdk = tasks.register<Exec>("cargoNdk") {
    description = "Builds libconic_ffi.so for ${abis.joinToString()}"
    workingDir = coreDir
    inputs.dir(coreDir.resolve("ffi/src"))
    inputs.dir(coreDir.resolve("platform/src"))
    inputs.dir(coreDir.resolve("player/src"))
    inputs.dir(coreDir.resolve("presenters/src"))
    inputs.dir(coreDir.resolve("vlc-sys/src"))
    outputs.dir(jniOut)
    doFirst { environment("ANDROID_NDK_HOME", ndkDir.get().asFile.absolutePath) }
    val args = mutableListOf("cargo", "ndk", "-P", "23", "-o", jniOut.get().asFile.absolutePath)
    abis.forEach { args += listOf("-t", it) }
    args += listOf("build", "-p", "ffi")
    if (rustProfile == "release") args += "--release"
    commandLine(args)
}

val copyLibvlc = tasks.register<Copy>("copyLibvlc") {
    description = "Copies the staged libvlc next to libconic_ffi.so"
    dependsOn(cargoNdk)
    abis.forEach { abi ->
        from(repo.resolve("engine/dist/android-$abi/lib")) {
            include("*.so")
            into(abi)
        }
    }
    into(jniOut)
    doFirst {
        abis.forEach { abi ->
            check(repo.resolve("engine/dist/android-$abi/lib/libvlc.so").exists()) {
                "libvlc for $abi is not staged: python engine/fetch.py android-$abi"
            }
        }
    }
}

val uniffiBindings = tasks.register<Exec>("uniffiBindings") {
    description = "Generates the Kotlin bindings from the built library"
    // Reads from jniLibs, which copyLibvlc also writes to.
    dependsOn(cargoNdk, copyLibvlc)
    workingDir = coreDir
    val lib = jniOut.get().asFile.resolve("${abis.first()}/libconic_ffi.so")
    inputs.file(lib)
    outputs.dir(bindingsOut)
    commandLine(
        "cargo", "run", "-q", "-p", "ffi", "--features", "bindgen-cli", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", lib.absolutePath, "--language", "kotlin", "--no-format",
        "--out-dir", bindingsOut.get().asFile.absolutePath,
    )
}

tasks.named("preBuild") { dependsOn(copyLibvlc, uniffiBindings) }
