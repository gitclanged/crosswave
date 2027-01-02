plugins {
    alias(libs.plugins.android)
    alias(libs.plugins.kotlin)
    alias(libs.plugins.compose)
}

android {
    namespace = "app.crosswave"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "app.crosswave"
        minSdk = 29
        targetSdk = 35
        versionCode = 12
        versionName = "1.1.5"
        ndk {
            abiFilters.addAll(providers.gradleProperty("crosswaveAbis").getOrElse("arm64-v8a").split(','))
        }
    }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { jniLibs.useLegacyPackaging = false }

    val store = System.getenv("CROSSWAVE_KEYSTORE")
    val password = System.getenv("CROSSWAVE_STORE_PASSWORD")
    val alias = System.getenv("CROSSWAVE_KEY_ALIAS")
    val key = System.getenv("CROSSWAVE_KEY_PASSWORD")
    val releaseKey = if (listOf(store, password, alias, key).all { !it.isNullOrBlank() }) {
        signingConfigs.create("distribution") {
            storeFile = file(store!!)
            storePassword = password
            keyAlias = alias
            keyPassword = key
        }
    } else {
        logger.warn("Crosswave signing variables are incomplete. Release will use the existing debug key for local testing.")
        signingConfigs.getByName("debug")
    }
    buildTypes {
        release {
            signingConfig = releaseKey
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    // AGP normally generates a missing debug key automatically. Use only an existing key.
    val debugStore = signingConfigs.getByName("debug").storeFile
    tasks.configureEach {
        if (name == "validateSigningDebug" || (name == "validateSigningRelease" && releaseKey.name == "debug")) {
            doFirst { check(debugStore?.isFile == true) { "Provide an existing Android debug key or configure release signing." } }
        }
    }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.material3)
    implementation(libs.activity)
    implementation(libs.core)
    implementation(libs.viewmodel)
    implementation(libs.coroutines)
    testImplementation(libs.junit)
}
